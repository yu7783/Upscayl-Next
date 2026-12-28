"""The Orca SR family: specialists fine-tuned from the released core model.

All members have the shape of the core model, so the app can mix their weights
at run time at no cost per frame (blend.py). `core` is the released model and is
not trained here; `anime` and `real` are.

    python training/family.py train anime --data DATA --core models/orca-sr-core-x2 --out OUT
    python training/family.py job --data DATA --core models/orca-sr-core-x2 --out OUT \
        --log family.log [--drive /content/drive] [--keep-runtime]

`train` leaves OUT/anime/last.pt and continues from it when run again; settings
for train.py may follow after `--`. `job` trains both members, evaluates them
(evaluate_family.py), exports what passes, saves Drive and releases the runtime.
"""

import signal
import sys
from pathlib import Path

sys.path.append(str(Path(__file__).resolve().parent))
import colab_job  # noqa: E402
import ncnn_model  # noqa: E402
import train  # noqa: E402

CH, DEPTH = 40, 8  # of the core model

# Clips of these that no member trains on, for the evaluation of `anime`.
HOLDOUT = "sol_levante,seder_masochism"

# The losses of the sharpening stage, weaker: the start is already a half
# sharpened model, and a member must not flicker more than it.
COMMON = {
    "iters": 20000, "lr": 5e-5, "target-sharpen": 0.25, "gan-weight": 0.005,
    "feature-weight": 1, "flicker-weight": 1, "general-share": 0.3,
    "holdout": HOLDOUT,
}

# `sources`: how the other 70 % of the samples are drawn.
MEMBERS = {
    "anime": {
        "damage": "anime", "chroma-weight": 0.5,
        "sources": "sol_levante=40,seder_masochism=30,big_buck_bunny=12,"
                   "sintel=10,elephants_dream=8",
    },
    "real": {
        "damage": "real",
        "sources": "pd12m_train=45,reds_train=25,tears_of_steel=12,"
                   "netflix_meridian=8,netflix_sparks=5,netflix_nocturne=5",
    },
}


def settings(member):
    """The train.py options of a member."""
    options = []
    for name, value in {**COMMON, **MEMBERS[member]}.items():
        options += [f"--{name}", str(value)]
    return ["--ch", str(CH), "--depth", str(DEPTH), *options]


def core_checkpoint(core, out):
    """The released weights as a checkpoint in `out`. `core` is a .pt file or the
    path of the shipped model without .param and .bin."""
    core = Path(core)
    if core.suffix == ".pt":
        return core
    path = out / "core" / "last.pt"
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        train.save_atomically(ncnn_model.checkpoint(core), path)
    return path


class Family(colab_job.Job):
    """colab_job.Job for both members in one session: train, train, evaluate."""

    def train(self):
        args = self.args
        root, common = args.out, list(args.train_args)
        good = True
        for member in MEMBERS:
            args.out = root / member
            args.out.mkdir(parents=True, exist_ok=True)
            # What the caller added comes last, so it wins.
            args.train_args = [*settings(member), *common]
            self.say(f"member {member}")
            try:
                good &= super().train()
            finally:
                args.out, args.train_args = root, common
        return good

    def results(self):
        args = self.args
        options = ["--data", args.data, "--out", args.out / "eval", "--core", args.base,
                   "--export", args.out / "export"]
        missing = False
        for member in MEMBERS:
            path = args.out / member / "last.pt"
            if path.exists():
                options += ["--member", f"{member}={path}"]
            else:
                self.say(f"no {path}")
                missing = True
        if "--member" not in options:
            return False
        good = self.run(self.script("evaluate_family.py", *options), args.step_minutes * 60)
        return good and not missing


def job(argv, out, core):
    """`argv` as for colab_job.py, without --base."""
    args = colab_job.parse(["--base", str(core_checkpoint(core, out)), *argv])
    held = colab_job.lock(args.lock)
    if held is None:
        print("a job is already running", flush=True)
        return 2
    work = Family(args)
    before = signal.signal(signal.SIGTERM, work.on_sigterm)
    try:
        return work.work()
    except colab_job.Stopped:
        work.say("stopped by SIGTERM; the runtime stays on")
        work.copy_log()
        return 143
    except Exception:
        import traceback

        work.say(traceback.format_exc() + "the job broke, the runtime stays on")
        work.copy_log()
        return 1
    finally:
        signal.signal(signal.SIGTERM, before)
        work.log.close()
        held.close()


def option(argv, name):
    """Takes `name VALUE` out of argv and returns VALUE."""
    if name not in argv[:-1]:
        raise SystemExit(f"{name} is required")
    at = argv.index(name)
    value = argv[at + 1]
    del argv[at : at + 2]
    return value


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    command = argv.pop(0) if argv else ""
    if command == "train" and argv and argv[0] in MEMBERS:
        member = argv.pop(0)
        extra = []
        if "--" in argv:
            cut = argv.index("--")
            argv, extra = argv[:cut], argv[cut + 1 :]
        core = option(argv, "--core")
        out = Path(option(argv, "--out"))
        start = core_checkpoint(core, out)
        train.main(["--out", str(out / member), "--init", str(start),
                    *settings(member), *argv, *extra])
        return 0
    if command == "job":
        cut = argv.index("--") if "--" in argv else len(argv)
        head, extra = argv[:cut], argv[cut:]
        core = option(head, "--core")
        out = Path(head[head.index("--out") + 1]) if "--out" in head[:-1] else None
        if out is None:
            raise SystemExit("--out is required")
        return job([*head, *extra], out, core)
    raise SystemExit(__doc__)


if __name__ == "__main__":
    sys.exit(main())
