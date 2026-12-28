//! How long the app takes to start. With `PDFAPP_MEASURE_LAUNCH=1` in the environment it prints the
//! milliseconds from the start of the process to the first frame, and quits.

pub const VARIABLE: &str = "PDFAPP_MEASURE_LAUNCH";

/// Whether the environment asks for the measure.
pub fn asked() -> bool {
    std::env::var_os(VARIABLE).is_some_and(|value| value == "1")
}

/// The milliseconds from when the system created the process, so loading the libraries counts too.
pub fn since_start_ms() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    elapsed_ms(&stat, &uptime)
}

/// What Linux counts process times in, a hundredth of a second, on every processor we build for.
const TICKS_PER_SECOND: f64 = 100.0;

/// From the contents of `/proc/self/stat` and `/proc/uptime`.
fn elapsed_ms(stat: &str, uptime: &str) -> Option<u64> {
    // The second field is the name of the program in brackets, and may hold anything.
    let (_, after_name) = stat.rsplit_once(')')?;
    // The start is the 22nd field of the line, the 20th after the name.
    let ticks: u64 = after_name.split_whitespace().nth(19)?.parse().ok()?;
    let now: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    let elapsed = now - ticks as f64 / TICKS_PER_SECOND;
    (elapsed >= 0.0).then(|| (elapsed * 1000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of `/proc/<pid>/stat` whose process started `ticks` after the boot.
    fn stat(name: &str, ticks: u64) -> String {
        let before = "S 1 1 1 0 -1 4194304 100 0 0 0 1 1 0 0 20 0 1 0";
        format!("42 ({name}) {before} {ticks} 1000000 200")
    }

    #[test]
    fn counts_from_the_start_of_the_process() {
        assert_eq!(
            elapsed_ms(&stat("pdfapp", 1000), "10.25 80.00\n"),
            Some(250)
        );
    }

    #[test]
    fn a_name_with_spaces_and_brackets_does_not_shift_the_fields() {
        assert_eq!(elapsed_ms(&stat("a) b (c", 500), "6.00 1.00"), Some(1000));
    }

    #[test]
    fn says_nothing_rather_than_a_wrong_number() {
        assert_eq!(elapsed_ms("42 (pdfapp) S 1", "10.00 1.00"), None);
        assert_eq!(elapsed_ms(&stat("pdfapp", 1000), ""), None);
        assert_eq!(elapsed_ms(&stat("pdfapp", 9000), "10.00 1.00"), None);
    }
}
