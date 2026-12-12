import argparse
import ctypes
import json
import math
import statistics
import subprocess
import time


def processes():
    result = subprocess.check_output(["ps", "-axo", "pid=,comm="], text=True)
    return {int(pid): command.strip() for pid, command in
            (line.strip().split(" ", 1) for line in result.splitlines())}


def coalition(pid):
    info = (ctypes.c_uint64 * 8)()
    size = libproc.proc_pidinfo(pid, 20, 0, info, ctypes.sizeof(info))
    if size < 16 or not info[0]:
        raise RuntimeError(f"Can't identify process group for {pid}")
    return info[0], info[1]


def usage(pid):
    fields = (ctypes.c_uint64 * 12)()
    if libproc.proc_pid_rusage(pid, 0, ctypes.byref(fields)) != 0:
        raise RuntimeError(f"Can't read process {pid}")
    return (fields[2] + fields[3]) * seconds_per_tick, fields[9] / 2**20, fields[8] / 2**20


def members(host, renderer, excluded):
    group = coalition(host)
    result = {host: "host"}
    if renderer:
        result[renderer] = "egui"
    for pid, command in processes().items():
        if pid in excluded or pid in result:
            continue
        if "/com.apple.WebKit." in command or command.endswith("/openless-native-capsule"):
            if coalition(pid) == group:
                result[pid] = command.split("/")[-1]
    return result


def summary(series):
    return {
        "median": round(statistics.median(series), 3),
        "p95": round(sorted(series)[math.ceil(len(series) * 0.95) - 1], 3),
    }


def measure(args):
    group = members(args.host, args.renderer, args.exclude)
    previous = {pid: usage(pid) for pid in group}
    last = time.monotonic()
    samples = []
    for _ in range(args.samples):
        time.sleep(args.interval)
        now = time.monotonic()
        current = {pid: usage(pid) for pid in group}
        cpu = sum(current[pid][0] - previous[pid][0] for pid in group)
        samples.append({
            "cpuPercent": cpu * 100 / (now - last),
            "physicalMiB": sum(entry[1] for entry in current.values()),
            "rssMiB": sum(entry[2] for entry in current.values()),
        })
        previous, last = current, now
    if members(args.host, args.renderer, args.exclude) != group:
        raise RuntimeError("Process membership changed during measurement")
    return {
        "samples": len(samples),
        "intervalSeconds": args.interval,
        "processes": list(group.values()),
        "metrics": {key: summary([sample[key] for sample in samples]) for key in samples[0]},
        "lastPhysicalMiB": [round(previous[pid][1], 3) for pid in group],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("host", type=int)
    parser.add_argument("--renderer", type=int)
    parser.add_argument("--exclude", nargs="*", type=int, default=[])
    parser.add_argument("--samples", type=int, default=20)
    parser.add_argument("--interval", type=float, default=1)
    libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
    timebase = (ctypes.c_uint32 * 2)()
    ctypes.CDLL(None).mach_timebase_info(ctypes.byref(timebase))
    seconds_per_tick = timebase[0] / timebase[1] / 1e9
    print(json.dumps(measure(parser.parse_args()), indent=2))
