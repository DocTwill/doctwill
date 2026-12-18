//! How much work something is, for tests. The clock on the wall also tells how busy the machine is.

/// Seconds that this thread had a processor. Where the system does not say, the time on the wall.
fn spent() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let told = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let used = told.and_then(|told| told.split_whitespace().next()?.parse::<f64>().ok());
    used.map_or_else(
        || {
            START
                .get_or_init(std::time::Instant::now)
                .elapsed()
                .as_secs_f64()
        },
        |nanoseconds| nanoseconds / 1e9,
    )
}

/// How many times as long four times as much takes: about 4 where the work grows with the input, 16
/// where everything is compared with everything. The shortest of three runs counts.
pub(crate) fn growth(size: usize, work: impl Fn(usize)) -> f64 {
    let least = |size: usize| {
        let runs = (0..3).map(|_| {
            let start = spent();
            work(size);
            spent() - start
        });
        runs.fold(f64::INFINITY, f64::min)
    };
    // The system counts in steps of some milliseconds.
    least(4 * size) / least(size).max(4e-3)
}
