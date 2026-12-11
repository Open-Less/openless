// Read-only sampler. Pick the host and its verified WebContent PID(s) from Activity
// Monitor's process group; never attribute another app's WebContent by name alone.
// swift sample-dictation-footprint.swift idle 7200 60 host:123 webcontent:456
// Repeat with capsule / captions / dictation100 after the same warmup on each build.
import Darwin
import Foundation

enum SamplingError: Error { case invalidArguments, processUnavailable(Int32) }
let args = Array(CommandLine.arguments.dropFirst())
guard args.count >= 4, ["idle", "capsule", "captions", "dictation100"].contains(args[0]),
      let seconds = Int(args[1]), (0...432000).contains(seconds),
      let interval = Int(args[2]), (1...3600).contains(interval) else {
    throw SamplingError.invalidArguments
}
let targets: [(role: String, pid: Int32)] = try args.dropFirst(3).map { arg in
    let parts = arg.split(separator: ":")
    guard parts.count == 2, ["host", "webcontent"].contains(parts[0]),
          let pid = Int32(parts[1]), pid > 0 else { throw SamplingError.invalidArguments }
    return (String(parts[0]), pid)
}
guard targets.filter({ $0.role == "host" }).count == 1,
      Set(targets.map(\.pid)).count == targets.count else { throw SamplingError.invalidArguments }
var births = [Int32: UInt64]()
let start = ProcessInfo.processInfo.systemUptime
print("scenario,elapsed_s,role,pid,physical_footprint_bytes,resident_bytes")
while true {
    let elapsed = ProcessInfo.processInfo.systemUptime - start
    for (role, pid) in targets {
        var info = rusage_info_v0()
        let result = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V0, $0) }
        }
        guard result == 0, births[pid] == nil || births[pid] == info.ri_proc_start_abstime else {
            throw SamplingError.processUnavailable(pid) // missing / replaced is not zero usage
        }
        births[pid] = info.ri_proc_start_abstime
        print("\(args[0]),\(Int(elapsed)),\(role),\(pid),\(info.ri_phys_footprint),\(info.ri_resident_size)")
    }
    fflush(stdout)
    guard elapsed < Double(seconds) else { break }
    Thread.sleep(forTimeInterval: min(Double(interval), Double(seconds) - elapsed))
}
