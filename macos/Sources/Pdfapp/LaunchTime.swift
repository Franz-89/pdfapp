import AppKit

/// Measures the time from the start of the process to a window that is drawn and answers. With
/// `PDFAPP_MEASURE_LAUNCH=1` in the environment it prints the milliseconds and quits.
@MainActor
enum LaunchTime {
    static func reportIfAsked() {
        guard ProcessInfo.processInfo.environment["PDFAPP_MEASURE_LAUNCH"] == "1" else { return }
        // The first turn of the loop draws the window; the one after is when it can answer.
        DispatchQueue.main.async {
            NSApp.windows.first?.displayIfNeeded()
            CATransaction.flush()
            DispatchQueue.main.async {
                print("launch-ms \(sinceStart())\(Unseen.remark)")
                fflush(stdout)
                exit(0)
            }
        }
    }

    /// From when the system created the process, so loading the libraries counts too.
    private static func sinceStart() -> Int {
        var request: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.size
        guard sysctl(&request, 4, &info, &size, nil, 0) == 0 else { return -1 }
        let started = info.kp_proc.p_un.__p_starttime
        let start = Double(started.tv_sec) + Double(started.tv_usec) / 1e6
        return Int((Date().timeIntervalSince1970 - start) * 1000)
    }
}
