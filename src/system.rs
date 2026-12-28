//! Reads how busy this computer is, for apps that are allowed to know.

/// Processor time from the first line of `/proc/stat`: busy ticks and all ticks.
pub fn ticks(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace();
    let mut next = || fields.next()?.parse::<u64>().ok();
    let (user, nice, system, idle, wait) = (next()?, next()?, next()?, next()?, next()?);
    let rest: u64 = fields
        .take(3)
        .filter_map(|field| field.parse::<u64>().ok())
        .sum();
    let busy = user + nice + system + rest;
    Some((busy, busy + idle + wait))
}

/// How many processor threads `/proc/stat` lists.
pub fn threads(stat: &str) -> usize {
    let numbered = |line: &&str| {
        line.strip_prefix("cpu")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    stat.lines().filter(numbered).count()
}

/// The share of processor time spent busy between two readings, from 0 to 1.
pub fn load(before: (u64, u64), after: (u64, u64)) -> Option<f64> {
    let (busy, all) = (
        after.0.checked_sub(before.0)?,
        after.1.checked_sub(before.1)?,
    );
    (all > 0).then(|| busy as f64 / all as f64)
}

/// Total and available memory in bytes, from `/proc/meminfo`.
pub fn memory(meminfo: &str) -> Option<(u64, u64)> {
    let bytes = |name: &str| {
        let line = meminfo.lines().find(|line| line.starts_with(name))?;
        let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kilobytes * 1024)
    };
    Some((bytes("MemTotal:")?, bytes("MemAvailable:")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 5 45 800 50 0 10 0 0 0\ncpu0 50 2 20 400 25 0 5 0 0 0\n\
        cpu1 50 3 25 400 25 0 5 0 0 0\nintr 12345\n";

    #[test]
    fn counts_busy_and_idle_processor_time() {
        assert_eq!(ticks(STAT), Some((160, 1010)));
        assert_eq!(threads(STAT), 2);
        assert_eq!(ticks("intr 1 2 3"), None);
    }

    #[test]
    fn load_is_the_busy_share_between_two_readings() {
        assert_eq!(load((160, 1010), (210, 1210)), Some(0.25));
        assert_eq!(load((160, 1010), (160, 1010)), None);
        assert_eq!(load((210, 1210), (160, 1010)), None);
    }

    #[test]
    fn reads_memory_in_bytes() {
        let meminfo = "MemTotal:        3883580 kB\nMemFree:          202072 kB\nMemAvailable:    1403340 kB\n";
        assert_eq!(memory(meminfo), Some((3883580 * 1024, 1403340 * 1024)));
        assert_eq!(memory("MemTotal: 1 kB\n"), None);
    }
}
