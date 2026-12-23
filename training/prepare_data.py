"""Download licence-clean sources and cut them into short high-resolution clips.

    python training/prepare_data.py --out DATA --sources training/sources.json

writes DATA/<train|val>/<source>/<clip>/0000.png ... and DATA/ATTRIBUTION.txt.
Only the parts that are needed are fetched: single frames, members of remote zip
files, or a seek into a remote video. Running it again continues.
"""

import argparse
import io
import json
import shutil
import subprocess
import threading
import time
import zipfile
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from pathlib import Path

import numpy as np
import requests
from PIL import Image

# Generic on purpose: no personal details go to the servers.
AGENT = "video-sr-training-data/1.0 (python-requests)"
PD_LICENCES = ("https://creativecommons.org/publicdomain/zero/1.0/",
               "https://creativecommons.org/publicdomain/mark/1.0/")

local = threading.local()  # connections and open zips are not shared


class Full(Exception):
    """The disk limit is reached."""


# ---- network ---------------------------------------------------------------

def session():
    if not hasattr(local, "session"):
        local.session = requests.Session()
        local.session.headers["User-Agent"] = AGENT
    return local.session


def request(url, method="GET", headers=None, stream=False):
    """One request, repeated after network errors and "too many requests"."""
    for attempt in range(6):
        pause = 2**attempt
        try:
            reply = session().request(method, url, headers=headers, stream=stream,
                                      timeout=60, allow_redirects=True)
            if reply.status_code not in (429, 500, 502, 503, 504):
                reply.raise_for_status()
                return reply
            after = reply.headers.get("Retry-After", "")
            pause = max(pause, int(after) if after.isdigit() else 0)
            problem = f"HTTP {reply.status_code}"
            if pause > 90:  # told to stay away for long: a later run tries again
                raise OSError(f"{url}: {problem}, retry after {pause} s")
        except (requests.ConnectionError, requests.Timeout) as error:
            problem = str(error)
        if attempt < 5:
            time.sleep(pause)
    raise OSError(f"{url}: {problem}")


def size_of(url):
    return int(request(url, "HEAD").headers["Content-Length"])


def fetch(url, start=None, length=None):
    """A whole small file, or a range of a large one, with its size checked."""
    headers = {} if start is None else {"Range": f"bytes={start}-{start + length - 1}"}
    for _ in range(3):
        reply = request(url, headers=headers)
        data = reply.content
        expected = length or int(reply.headers.get("Content-Length", len(data)))
        if len(data) == expected:
            return data
    raise OSError(f"{url}: incomplete download")


def download(url, path, size):
    """A large file into `path`, continuing a partial download."""
    if path.exists() and path.stat().st_size == size:
        return
    part = path.with_name(path.name + ".part")
    for _ in range(20):
        have = part.stat().st_size if part.exists() else 0
        if have >= size:
            break
        try:
            reply = request(url, headers={"Range": f"bytes={have}-"}, stream=True)
            # 200 instead of 206: the server sends everything from the start.
            with open(part, "ab" if reply.status_code == 206 else "wb") as file:
                for block in reply.iter_content(1 << 20):
                    file.write(block)
        except requests.RequestException as error:  # broke off while reading
            print(f"  interrupted, continuing: {error}", flush=True)
            time.sleep(5)
    if not part.exists() or part.stat().st_size != size:
        part.unlink(missing_ok=True)
        raise OSError(f"{url}: incomplete download")
    part.replace(path)


class RemoteFile(io.RawIOBase):
    """Enough of a file for zipfile to read single members over HTTP."""

    def __init__(self, url):
        self.url, self.size, self.position = url, size_of(url), 0
        self.start, self.buffer = 0, b""

    def seekable(self):
        return True

    def readable(self):
        return True

    def tell(self):
        return self.position

    def seek(self, offset, whence=0):
        self.position = (0, self.position, self.size)[whence] + offset
        return self.position

    def read(self, length=-1):
        end = self.size if length < 0 else min(self.size, self.position + length)
        if end <= self.position:
            return b""
        if self.position < self.start or end > self.start + len(self.buffer):
            # A little more than asked: zipfile reads headers in tiny pieces.
            want = min(max(end - self.position, 8192), self.size - self.position)
            self.buffer = fetch(self.url, self.position, want)
            self.start = self.position
        data = self.buffer[self.position - self.start : end - self.start]
        self.position = end
        return data


# ---- disk ------------------------------------------------------------------

class Disk:
    """Counts every byte under the output folder against the limit."""

    def __init__(self, folder, limit):
        self.limit = limit
        self.used = sum(p.stat().st_size for p in folder.rglob("*") if p.is_file())
        self.lock = threading.Lock()

    def take(self, size):
        with self.lock:
            if self.used + size > self.limit:
                return False
            self.used += size
            return True

    def free(self, size):
        with self.lock:
            self.used -= size


# ---- pictures --------------------------------------------------------------

def even(value):
    return max(2, round(value / 2) * 2)


def decode(data, scale):
    """PNG or JPEG bytes -> RGB array at `scale`."""
    image = Image.open(io.BytesIO(data)).convert("RGB")
    if scale != 1:
        size = (even(image.width * scale), even(image.height * scale))
        image = image.resize(size, Image.Resampling.LANCZOS)
    return np.array(image)


def ffmpeg_output(arguments, data=None):
    done = subprocess.run(["ffmpeg", "-v", "error"] + arguments, input=data or b"", capture_output=True, timeout=900)
    if done.returncode or not done.stdout:
        raise OSError("ffmpeg: " + done.stderr.decode(errors="replace")[-300:])
    return done.stdout


def rgb_filter(size=""):
    # HD video is BT.709; ffmpeg would otherwise assume BT.601 for untagged files.
    return f"scale={size}in_color_matrix=bt709:flags=lanczos+accurate_rnd+full_chroma_int,format=rgb24"


def grey(image):
    return image @ np.array([0.299, 0.587, 0.114], np.float32)


def unusable(frame, kind):
    """Black frames, and title or credit frames: mostly one flat colour."""
    g = grey(frame)[::4, ::4]
    if g.mean() < 20 or g.std() < 8:
        return "dark or empty"
    flat = np.mean(np.abs(g - np.median(g)) < 6)
    # Drawings have large flat areas by nature, so they get more room.
    if flat > (0.92 if kind == "drawn" else 0.7):
        return "title or credits"
    return None


def sharpness(tile):
    """The strongest edges: low everywhere means blurred or out of focus."""
    g = grey(tile)
    lap = 4 * g[1:-1, 1:-1] - g[:-2, 1:-1] - g[2:, 1:-1] - g[1:-1, :-2] - g[1:-1, 2:]
    return float(np.percentile(np.abs(lap), 99))


def detail_window(frame, size):
    """Top, left, height and width of the square with the most edges."""
    g = grey(frame)
    height, width = g.shape
    h, w = min(size, height) // 4 * 4, min(size, width) // 4 * 4

    def places(total, window):
        return sorted({*range(0, total - window + 1, max(window // 2, 1)), total - window})

    def edges(place):
        part = g[place[0] : place[0] + h : 2, place[1] : place[1] + w : 2]
        return np.abs(np.diff(part, axis=0)).mean() + np.abs(np.diff(part, axis=1)).mean()

    top, left = max(((y, x) for y in places(height, h) for x in places(width, w)), key=edges)
    return top, left, h, w


def cut(frames, kind, tile):
    """The same window of consecutive frames, or None if they are no good.
    Stops reading `frames` at the first bad one."""
    tiles, window, previous = [], None, None
    for frame in frames:
        if unusable(frame, kind):
            return None
        small = grey(np.array(Image.fromarray(frame).resize((64, 36), Image.Resampling.BOX)))
        # A large jump between two frames is a scene cut (or a flash).
        if previous is not None and np.abs(small - previous).mean() > 25:
            return None
        previous = small
        if window is None:
            window = detail_window(frame, tile)
        top, left, h, w = window
        tiles.append(frame[top : top + h, left : left + w].copy())
        if len(tiles) == 1 and sharpness(tiles[0]) < 12:
            return None
    return tiles or None


# ---- sources ---------------------------------------------------------------

def spread(number, low, high):
    """Candidate positions that stay well spread however many are used."""
    at = (number * 0.6180339887 + 0.31) % 1
    return int(low + at * max(high - low, 0))


class Source:
    def __init__(self, entry, options):
        self.__dict__.update(entry)
        self.entry, self.options = entry, options
        self.lock = threading.Lock()
        self.ready = None

    def once(self, prepare):
        with self.lock:
            if self.ready is None:
                try:
                    self.ready = prepare()
                except Exception as error:  # do not repeat it for every clip
                    self.ready = error
        if isinstance(self.ready, Exception):
            raise self.ready
        return self.ready


class PngSequence(Source):
    def frames_of(self, number):
        low, high = getattr(self, "range", (0, 1))
        first = 1 + spread(number, low * self.frames, high * self.frames - self.options.frames)
        for index in range(first, first + self.options.frames):
            yield decode(fetch(self.url % index), self.scale)


class Zip(Source):
    """Remote zips of frames; a folder inside is one shot or one zip's range."""

    def open(self, url):
        if not hasattr(local, "zips"):
            local.zips = {}
        if url not in local.zips:
            archive = zipfile.ZipFile(RemoteFile(url))
            folders = {}
            for name in sorted(archive.namelist()):
                if name.lower().endswith((".png", ".j2k")):
                    folders.setdefault(name.rpartition("/")[0], []).append(name)
            local.zips[url] = archive, [folders[key] for key in sorted(folders)]
        return local.zips[url]

    def frames_of(self, number):
        archive, folders = self.open(self.urls[number % len(self.urls)])
        names = folders[spread(number, 0, len(folders))]
        first = spread(number * 7 + 3, 0, len(names) - self.options.frames + 1)
        for name in names[first : first + self.options.frames]:
            data = archive.read(name)  # zipfile checks size and CRC
            if name.lower().endswith(".j2k"):
                data = ffmpeg_output(["-f", "j2k_pipe", "-i", "pipe:0", "-vf", rgb_filter(),
                                      "-f", "image2pipe", "-c:v", "png", "pipe:1"], data)
            yield decode(data, self.scale)


class Video(Source):
    """Seeks into the video. Small files are fetched whole if they fit: that is
    faster and kinder to the server than many range requests."""

    def prepare(self):
        source, disk = self.url, self.options.disk
        if self.download:
            path = self.options.out / ".cache" / f"{self.id}{Path(self.url).suffix}"
            part = path.with_name(path.name + ".part")
            size = size_of(self.url)
            have = sum(p.stat().st_size for p in (path, part) if p.exists())
            # Never more than half of the room for one video, so that clips fit.
            if have >= size or (size <= disk.limit / 2 and disk.take(size - have)):
                print(f"{self.id}: downloading {size / 1e6:.0f} MB", flush=True)
                download(self.url, path, size)
                source = str(path)
        command = ["ffprobe", "-v", "error", "-select_streams", "v:0", "-of", "json",
                   "-show_entries", "stream=width,height:format=duration"]
        if source.startswith("http"):
            command += ["-user_agent", AGENT]
        probe = subprocess.run(command + [source], capture_output=True, check=True, timeout=300)
        info = json.loads(probe.stdout)
        stream = info["streams"][0]
        size = even(stream["width"] * self.scale), even(stream["height"] * self.scale)
        return source, size, float(info["format"]["duration"])

    def frames_of(self, number):
        source, (width, height), duration = self.once(self.prepare)
        low, high = getattr(self, "range", (0, 1))
        second = spread(number, low * duration * 1000, high * duration * 1000) / 1000
        remote = []
        if source.startswith("http"):
            remote = ["-user_agent", AGENT, "-reconnect", "1", "-reconnect_streamed", "1",
                      "-reconnect_delay_max", "30"]
        raw = ffmpeg_output(remote + [
            "-ss", f"{second:.3f}", "-i", source, "-map", "0:v:0",
            "-frames:v", str(self.options.frames),
            "-vf", rgb_filter(f"{width}:{height}:"), "-f", "rawvideo", "pipe:1"])
        step = width * height * 3
        for at in range(0, len(raw) - step + 1, step):
            yield np.frombuffer(raw, np.uint8, step, at).reshape(height, width, 3)


class Pd12m(Source):
    """Single public-domain photos, listed in a parquet file."""

    def prepare(self):
        cache = self.options.out / ".cache"
        chosen = cache / f"{self.id}.json"
        if not chosen.exists():
            import pyarrow.parquet

            path = cache / f"{self.id}.parquet"
            size = size_of(self.url)
            if not self.options.disk.take(size):
                raise Full(f"{self.id}: no room for its {size / 1e6:.0f} MB list")
            download(self.url, path, size)
            table = pyarrow.parquet.read_table(
                path, columns=["url", "width", "height", "license", "mime_type"]).to_pydict()
            urls = [
                url for url, width, height, licence, mime in zip(*table.values())
                if width >= 2500 and height >= 1800 and licence in PD_LICENCES
                and mime in ("image/jpeg", "image/png")
            ]
            order = np.random.default_rng(0).permutation(len(urls))[: self.clips * 3]
            chosen.write_text(json.dumps([urls[i] for i in order]), encoding="utf-8")
            path.unlink()
            self.options.disk.free(size)
            self.options.disk.take(chosen.stat().st_size)
        return json.loads(chosen.read_text(encoding="utf-8"))

    def frames_of(self, number):
        urls = self.once(self.prepare)
        if number < len(urls):
            yield decode(fetch(urls[number]), self.scale)


METHODS = {"png_sequence": PngSequence, "zip": Zip, "video": Video, "pd12m": Pd12m}


# ---- main ------------------------------------------------------------------

def make_clip(source, number, out, disk):
    """'kept', 'rejected' (never tried again) or 'skipped' (tried next time)."""
    name = f"{number:05d}"
    final = out / source.split / source.id / name
    rejected = out / ".rejected" / f"{source.id}-{name}"
    tiles = cut(source.frames_of(number), source.kind, source.options.tile)
    needed = 1 if source.kind == "photo" else source.options.frames
    if tiles is None or len(tiles) < needed:
        rejected.touch()
        return "rejected"
    files = []
    for tile in tiles:
        buffer = io.BytesIO()
        Image.fromarray(tile).save(buffer, "PNG")
        files.append(buffer.getvalue())
    if not disk.take(sum(map(len, files))):
        raise Full("disk limit reached")
    temporary = out / ".tmp" / f"{source.id}-{name}"
    temporary.mkdir()
    for index, data in enumerate(files):
        (temporary / f"{index:04d}.png").write_bytes(data)
    final.parent.mkdir(parents=True, exist_ok=True)
    temporary.rename(final)  # a clip is there completely or not at all
    return "kept"


def attribution(out, sources):
    lines = ["Training data. Frames were cropped and resized; the training code",
             "additionally degrades them. Not redistributed with the app.", ""]
    for source in sources:
        if any((out / source.split / source.id).glob("*")):
            lines += [f"{source.id} ({source.split}): {source.attribution}",
                      f"  licence: {source.licence}, {source.licence_url}",
                      f"  from: {source.entry.get('url') or source.entry['urls'][0]}", ""]
    (out / "ATTRIBUTION.txt").write_text("\n".join(lines), encoding="utf-8")


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    add = parser.add_argument
    add("--out", type=Path, required=True, help="the DATA folder")
    add("--sources", type=Path, default=Path(__file__).with_name("sources.json"))
    add("--limit-mb", type=int, default=8000, help="hard limit for everything in --out")
    add("--only", help="comma separated source ids")
    add("--frames", type=int, default=7, help="frames per clip")
    add("--tile", type=int, default=512, help="largest side of the saved square")
    add("--jobs", type=int, default=4, help="downloads at once")
    return parser.parse_args(argv)


def main(argv=None):
    args = parse(argv)
    for tool in ("ffmpeg", "ffprobe"):
        if not shutil.which(tool):
            raise SystemExit(f"{tool} is not on the PATH")
    entries = json.loads(args.sources.read_text(encoding="utf-8"))
    if args.only:
        wanted = args.only.split(",")
        unknown = set(wanted) - {e["id"] for e in entries}
        if unknown:
            raise SystemExit(f"unknown sources: {', '.join(sorted(unknown))}")
        entries = [e for e in entries if e["id"] in wanted]

    out = args.out
    shutil.rmtree(out / ".tmp", ignore_errors=True)
    for folder in (".tmp", ".cache", ".rejected"):
        (out / folder).mkdir(parents=True, exist_ok=True)
    args.disk = disk = Disk(out, args.limit_mb * 1_000_000)
    sources = [METHODS[e["method"]](e, args) for e in entries]

    kept = {s.id: len(list((out / s.split / s.id).glob("*"))) for s in sources}
    failures = dict.fromkeys(kept, 0)
    # Interleaved by share of each source, so that any limit gives a mixture.
    # Numbers past s.clips replace rejected ones.
    todo = sorted(
        (((number + 1) / s.clips, index, number)
         for index, s in enumerate(sources) for number in range(s.clips * 2)),
    )

    def next_job():
        while todo:
            _, index, number = todo.pop(0)
            source = sources[index]
            name = f"{number:05d}"
            if (kept[source.id] < source.clips and failures[source.id] < 8
                    and not (out / source.split / source.id / name).exists()
                    and not (out / ".rejected" / f"{source.id}-{name}").exists()):
                return source, number
        return None

    stopped, running, report = False, {}, time.monotonic()
    pool = ThreadPoolExecutor(args.jobs)
    try:
        while True:
            while not stopped and len(running) < args.jobs and (job := next_job()):
                running[pool.submit(make_clip, *job, out, disk)] = job[0]
            if not running:
                break
            for future in wait(running, return_when=FIRST_COMPLETED).done:
                source = running.pop(future)
                try:
                    if future.result() == "kept":
                        kept[source.id] += 1
                    failures[source.id] = 0
                except Full as error:
                    if not stopped:
                        print(error, flush=True)
                    stopped = True
                except Exception as error:  # one bad file must not end the run
                    failures[source.id] += 1
                    print(f"{source.id}: {str(error)[:300]}", flush=True)
                    if failures[source.id] == 8:
                        print(f"{source.id}: giving up for now; run again later", flush=True)
            if time.monotonic() - report > 30:
                report = time.monotonic()
                print(f"{sum(kept.values())} clips, {disk.used / 1e6:.0f} MB", flush=True)
    finally:
        pool.shutdown(cancel_futures=True)
        attribution(out, sources)

    # Downloaded videos are only needed while there is still something to cut.
    for source in sources:
        if kept[source.id] >= source.clips:
            for path in (out / ".cache").glob(f"{source.id}.*"):
                if path.suffix != ".json":
                    path.unlink()
    for source in sources:
        print(f"{source.split:6}{source.id:20}{kept[source.id]:5} of {source.clips}")
    total = sum(kept.values())
    print(f"{total} clips in {out}, {disk.used / 1e6:.0f} of {args.limit_mb} MB")
    if not total:
        raise SystemExit("nothing was prepared")


if __name__ == "__main__":
    main()
