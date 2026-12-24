"""Run the sharpening stage on Colab without depending on a notebook cell.

    python -u colab_job.py --data DATA --out OUT --base BASE/last.pt --log job.log \
        -- --ch 40 --depth 8 --iters 60000 ...   (settings for train.py)

Trains (continuing after a crash), blends the result with the base model,
evaluates and exports everything, saves Google Drive and releases the runtime.
SIGTERM stops training after a save and then exits, leaving the runtime on.
"""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

SHARES = (0.3, 0.5, 0.7)
FLUSH = ("from google.colab import drive; "
         "drive.flush_and_unmount(timeout_ms=900000)")


class Stopped(Exception):
    """SIGTERM arrived."""


class Job:
    def __init__(self, args):
        self.args = args
        self.deadline = time.monotonic() + args.hours * 3600
        self.log = open(args.log, "a", encoding="utf-8")
        self.stop = False
        self.child = None

    def say(self, text):
        self.log.write(f"{time.strftime('%H:%M:%S')} {text}\n")
        self.log.flush()

    def on_sigterm(self, *_):
        self.stop = True
        if self.child is not None:
            self.child.terminate()  # train.py saves and exits

    def check_stop(self):
        if self.stop:
            raise Stopped

    def run(self, command, timeout):
        """Run a command into the log. True if it exited with 0."""
        self.check_stop()
        command = [str(part) for part in command]
        self.say("$ " + " ".join(command))
        self.child = subprocess.Popen(command, stdout=self.log, stderr=subprocess.STDOUT)
        try:
            if self.stop:  # arrived while starting
                self.child.terminate()
            code = self.wait(timeout)
        finally:
            self.child = None
        self.say(f"exit {code}")
        self.check_stop()
        return code == 0

    def wait(self, timeout):
        """The exit code. A command over its time is asked to stop, then killed."""
        end = time.monotonic() + timeout
        while True:
            try:
                # Short waits, so that the signal handler runs soon everywhere.
                return self.child.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                if time.monotonic() > end:
                    break
        self.say("over the time limit, stopping it")
        self.child.terminate()
        try:
            return self.child.wait(timeout=600)
        except subprocess.TimeoutExpired:
            self.child.kill()
            return self.child.wait()

    def script(self, name, *options):
        return [self.args.python, "-u", self.args.code / name, *options]

    def train(self):
        """Up to --attempts runs; each continues from the last checkpoint."""
        args = self.args
        for attempt in range(1, args.attempts + 1):
            left = self.deadline - time.monotonic()
            minutes = left / 60 - args.reserve_minutes
            if minutes <= 0:
                self.say("no time left for training")
                return False
            self.say(f"training, attempt {attempt} of {args.attempts}")
            options = [*args.train_args, "--data", args.data, "--out", args.out,
                       "--init", args.base, "--resume", "auto",
                       "--max-minutes", f"{minutes:.1f}"]
            if args.raw_cache:
                options += ["--raw-cache", args.raw_cache]
            if self.run(self.script("train.py", *options), left):
                return True
            time.sleep(args.retry_seconds)
            self.check_stop()
        self.say("training failed every time")
        return False

    def results(self):
        """Blend, evaluate and export what there is. True if all of it worked."""
        args = self.args
        sharp = args.out / "last.pt"
        if not sharp.exists():
            self.say(f"no {sharp}, nothing to evaluate")
            return False
        step = args.step_minutes * 60
        (args.out / "blends").mkdir(exist_ok=True)
        good = True
        blends = []
        for share in SHARES:
            path = args.out / "blends" / f"share-{share}.pt"
            command = self.script("blend.py", args.base, sharp, "--share", share,
                                  "--out", path)
            if self.run(command, step):
                blends.append(path)
            else:
                good = False
        models = [args.base, *blends, sharp]
        good &= self.run(self.script("evaluate.py", "--data", args.data,
                                     "--out", args.out / "eval", *models), step)
        names = [args.base.parent.name, *(f"{args.out.name}-{p.stem}" for p in blends),
                 args.out.name]
        for model, name in zip(models, names):
            command = self.script("ncnn_export.py", model, args.out / "export" / name)
            good &= self.run(command, step)
        return good

    def copy_log(self):
        try:
            shutil.copyfile(self.args.log, self.args.out / "job.log")
            return True
        except OSError as error:
            self.say(f"could not copy the log: {error}")
            return False

    def mounted(self):
        return self.args.drive is None or os.path.ismount(self.args.drive)

    def flush(self):
        """Write Drive out and unmount it, in two tries at most."""
        for _ in range(2):
            # Without the mount the files are only on the runtime's own disk, and
            # flushing would "succeed" without saving anything.
            if not self.mounted():
                self.say(f"{self.args.drive} is not mounted")
                return False
            if self.run([self.args.python, "-c", self.args.flush], 1000):
                return True
        return False

    def unassign(self):
        url = self.args.unassign_url
        if not url:
            address = os.environ.get("TBE_RUNTIME_ADDR")
            if not address:
                self.say("TBE_RUNTIME_ADDR is not set, the runtime stays on")
                return False
            url = f"http://{address}/unassign"
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            opener.open(urllib.request.Request(url, data=b"", method="POST"), timeout=60)
        except OSError as error:
            self.say(f"unassign failed, the runtime stays on: {error}")
            return False
        self.say("runtime released")
        return True

    def work(self):
        """The whole job. Returns the exit code."""
        args = self.args
        args.out.mkdir(parents=True, exist_ok=True)
        good = self.train()
        self.copy_log()
        good &= self.results()
        self.check_stop()
        self.say("finished" if good else "finished with errors, see above")
        if not self.copy_log():
            self.say("the runtime stays on")
            return 1
        if args.keep_runtime:
            self.say("--keep-runtime: the runtime stays on")
            self.copy_log()
            return 0 if good else 1
        if not self.flush():
            self.say("Drive was not saved, the runtime stays on")
            self.copy_log()
            return 1
        self.check_stop()
        if not self.unassign():
            return 1
        return 0 if good else 1


def lock(path):
    """Hold `path` for as long as this process lives. None if another job does."""
    file = open(path, "a+", encoding="utf-8")
    try:
        import fcntl
    except ImportError:  # Windows, only for trying things out
        fcntl = None
    if fcntl:
        try:
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            file.close()
            return None
    file.seek(0)
    file.truncate()
    file.write(str(os.getpid()))
    file.flush()
    return file


def parse(argv):
    argv = list(sys.argv[1:] if argv is None else argv)
    train_args = []
    if "--" in argv:
        cut = argv.index("--")
        argv, train_args = argv[:cut], argv[cut + 1 :]
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    add = parser.add_argument
    add("--data", type=Path, required=True)
    add("--out", type=Path, required=True)
    add("--base", type=Path, required=True, help="last.pt of the base model")
    add("--log", type=Path, required=True, help="local log, copied into --out")
    add("--lock", type=Path, help="default: --log with .lock added")
    add("--raw-cache", type=Path)
    add("--hours", type=float, default=5, help="time limit of the whole job")
    add("--attempts", type=int, default=3)
    add("--reserve-minutes", type=float, default=30, help="kept for what follows training")
    add("--step-minutes", type=float, default=30, help="limit of each later step")
    add("--retry-seconds", type=float, default=30)
    add("--code", type=Path, default=Path(__file__).resolve().parent)
    add("--python", default=sys.executable)
    add("--drive", type=Path, help="Drive mount point; checked before flushing")
    add("--flush", default=FLUSH, help="Python code that saves Drive")
    add("--unassign-url", help="default: from TBE_RUNTIME_ADDR")
    add("--keep-runtime", action="store_true", help="do not release the runtime")
    args = parser.parse_args(argv)
    args.train_args = train_args
    args.lock = args.lock or Path(f"{args.log}.lock")
    return args


def main(argv=None):
    args = parse(argv)
    held = lock(args.lock)
    if held is None:
        print("a job is already running", flush=True)
        return 2
    job = Job(args)
    before = signal.signal(signal.SIGTERM, job.on_sigterm)
    try:
        return job.work()
    except Stopped:
        job.say("stopped by SIGTERM; nothing evaluated or released, the runtime stays on")
        job.copy_log()
        return 143
    except Exception:
        import traceback

        job.say(traceback.format_exc() + "the job broke, the runtime stays on")
        job.copy_log()
        return 1
    finally:
        signal.signal(signal.SIGTERM, before)
        job.log.close()
        held.close()


if __name__ == "__main__":
    sys.exit(main())
