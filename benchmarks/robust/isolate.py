"""Confine each reader and its descendants. No unconfined fallback."""

from __future__ import annotations

import os
import shutil
import signal
import subprocess
import sys
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
LIMIT = 2 << 30
# Processor seconds for one file and allowed CPU. The wall clock only ends a reader that waits for something.
SECONDS = 60
WALL = 900
LIB_THREADS = (
    "RAYON_NUM_THREADS",
    "OMP_NUM_THREADS",
    "OPENBLAS_NUM_THREADS",
    "MKL_NUM_THREADS",
    "NUMEXPR_NUM_THREADS",
    "TOKIO_WORKER_THREADS",
)
BUBBLEWRAP = (
    "The readers run in a bubblewrap sandbox, but bwrap is not on the PATH. Install bubblewrap, for example "
    "with sudo apt install bubblewrap (Debian, Ubuntu) or sudo dnf install bubblewrap (Fedora)."
)


def require_bubblewrap():
    """The sandbox is not optional: without it the harness stops before the first file, and says how to get it."""
    if shutil.which("bwrap") is None:
        raise SystemExit(BUBBLEWRAP)


def scope(env, folder, threads=1, *, artifacts=None, command=None):
    """Only expose the installed software, private work folder and optional model directory."""
    require_bubblewrap()
    unit = "robust-" + uuid.uuid4().hex + ".scope"
    cpus = sorted(os.sched_getaffinity(0))[:threads]
    if len(cpus) != threads or not 1 <= threads <= 4:
        raise ValueError("Expected one to four available CPUs")
    args = [
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--unit",
        unit,
        "-p",
        f"MemoryMax={LIMIT}",
        "-p",
        "MemorySwapMax=0",
        "-p",
        "TasksMax=1024",
        "taskset",
        "-c",
        ",".join(map(str, cpus)),
        "prlimit",
        "--core=0:0",
        "--fsize=134217728:134217728",
        "--nofile=1024:1024",
        "--",
        "bwrap",
        "--unshare-all",
        "--die-with-parent",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/sbin",
        "/sbin",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--dir",
        "/tmp/home",
        "--bind",
        str(folder.absolute()),
        "/work",
        "--chdir",
        "/work",
        "--ro-bind",
        str(HERE),
        "/driver",
        "--ro-bind",
        str(HERE.parent / "engines"),
        "/engines",
    ]
    for path in (
        "/lib64",
        "/etc/ld.so.cache",
        "/etc/fonts",
        "/etc/localtime",
        "/etc/libreoffice",
        "/etc/java-8-openjdk",
        "/etc/alternatives",
        "/etc/papersize",
        "/etc/mime.types",
        "/etc/passwd",
        "/etc/group",
        "/var/cache/fontconfig",
        "/sys/devices/system/cpu",
    ):
        if Path(path).exists():
            args.extend(["--ro-bind", path, path])
    settings = {
        "PATH": "/usr/bin:/bin",
        "HOME": "/tmp/home",
        "LANG": "C.UTF-8",
        "TMPDIR": "/tmp",
        "HF_HUB_OFFLINE": "1",
        "TRANSFORMERS_OFFLINE": "1",
        "MALLOC_ARENA_MAX": "2",
        "TOKENIZERS_PARALLELISM": "false",
        "CUDA_VISIBLE_DEVICES": "",
        "SAL_USE_VCLPLUGIN": "svp",
    }
    settings.update({key: str(threads) for key in LIB_THREADS})
    if artifacts:
        args.extend(["--ro-bind", str(artifacts.absolute()), "/models"])
        settings["DOCLING_ARTIFACTS_PATH"] = "/models"
    if env:
        args.extend(["--ro-bind", str(env.absolute()), "/venv"])
        # An editable maturin installation points at this package via an absolute .pth.
        if env.absolute() == Path(sys.prefix).absolute():
            package = HERE.parents[1] / "bindings/python/python"
            args.extend(["--ro-bind", str(package), str(package)])
    for key, value in settings.items():
        args.extend(["--setenv", key, value])
    if command is None:
        command = ["/venv/bin/python", "-I", "-B", "/driver/reader.py"]
    return unit, args + command


def stop(unit, proc):
    """Kill the scope on a deadline, including descendants outside the process group."""
    subprocess.run(
        ["systemctl", "--user", "kill", "--signal=KILL", unit], capture_output=True, timeout=10, check=False
    )
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait(timeout=10)


def transform(folder, program, *args):
    """Run a format writer with the same limits as a reader."""
    path = Path(shutil.which(program) or program).resolve(strict=True)
    command = [str(path), *args]
    if not path.is_relative_to("/usr"):
        command = ["--ro-bind", str(path), "/tool", "/tool", *args]
    unit, cmd = scope(None, folder, command=command)
    with subprocess.Popen(
        cmd,
        start_new_session=True,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    ) as proc:
        try:
            log = proc.communicate(timeout=WALL)[0]
        except subprocess.TimeoutExpired:
            stop(unit, proc)
            raise
        if proc.returncode:
            raise RuntimeError(f"{program} exited {proc.returncode}: {log[:512]!r}")
