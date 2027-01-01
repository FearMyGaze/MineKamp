//! Performance monitoring: real process CPU/RSS sampling, optional JVM heap
//! sampling through `jcmd`, profile/world disk usage, and optional Spark
//! TPS/tick-duration log parsing.
//!
//! No telemetry is estimated. When a measurement is unavailable (for example
//! no Spark output has been captured yet, or the Java runtime has no `jcmd`),
//! callers receive `None`/no sample and must present the value as unavailable.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{CoreError, CoreResult};

/// Interval between live CPU/RSS/JVM/disk samples while the server runs.
pub const PERFORMANCE_SAMPLE_INTERVAL_MS: u64 = 5_000;
/// Stored performance samples retained per profile.
pub const MAX_STORED_PERFORMANCE_SAMPLES: usize = 720;
/// Stored tick metric records retained per profile.
pub const MAX_STORED_TICK_METRICS: usize = 720;
/// Spark command sent to collect TPS and tick duration statistics.
pub const SPARK_TPS_COMMAND: &str = "spark tps";
/// Time allowed for Spark output before the query is reported as unanswered.
pub const SPARK_QUERY_TIMEOUT_MS: u128 = 5_000;

const EXTERNAL_COMMAND_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_DISK_SCAN_ENTRIES: usize = 50_000;

/// One persisted process/JVM/disk metric sample.
#[derive(Debug, Clone, PartialEq)]
pub struct PerformanceSample {
    pub id: i64,
    pub profile_id: String,
    pub sampled_at_unix: u64,
    pub cpu_percent: Option<f64>,
    pub rss_bytes: Option<u64>,
    pub jvm_heap_used_bytes: Option<u64>,
    pub jvm_heap_max_bytes: Option<u64>,
    pub disk_usage_bytes: Option<u64>,
    pub world_size_bytes: Option<u64>,
}

/// Real process measurements from `ps`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessMetrics {
    pub cpu_percent: f64,
    pub rss_bytes: u64,
}

/// Real JVM heap measurements parsed from `jcmd <pid> GC.heap_info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JvmHeapMetrics {
    pub used_bytes: u64,
    pub max_bytes: u64,
}

/// One persisted TPS/tick-duration measurement from optional server
/// instrumentation (for example Spark).
#[derive(Debug, Clone, PartialEq)]
pub struct TickMetrics {
    pub id: i64,
    pub profile_id: String,
    pub recorded_at_unix: u64,
    pub tps_5s: Option<f64>,
    pub tps_10s: Option<f64>,
    pub tps_1m: Option<f64>,
    pub tps_5m: Option<f64>,
    pub tps_15m: Option<f64>,
    pub tick_min_ms_1m: Option<f64>,
    pub tick_median_ms_1m: Option<f64>,
    pub tick_p95_ms_1m: Option<f64>,
    pub tick_max_ms_1m: Option<f64>,
    pub source: String,
}

impl TickMetrics {
    pub fn new(profile_id: impl Into<String>, recorded_at_unix: u64) -> Self {
        Self {
            id: 0,
            profile_id: profile_id.into(),
            recorded_at_unix,
            tps_5s: None,
            tps_10s: None,
            tps_1m: None,
            tps_5m: None,
            tps_15m: None,
            tick_min_ms_1m: None,
            tick_median_ms_1m: None,
            tick_p95_ms_1m: None,
            tick_max_ms_1m: None,
            source: "spark".to_string(),
        }
    }

    pub fn has_any_measurement(&self) -> bool {
        self.tps_5s.is_some()
            || self.tps_10s.is_some()
            || self.tps_1m.is_some()
            || self.tps_5m.is_some()
            || self.tps_15m.is_some()
            || self.tick_min_ms_1m.is_some()
            || self.tick_median_ms_1m.is_some()
            || self.tick_p95_ms_1m.is_some()
            || self.tick_max_ms_1m.is_some()
    }
}

/// Collects one real sample. Process CPU/RSS is required; JVM heap and disk
/// usage are optional and reported as `None` when unavailable.
pub fn collect_performance_sample(
    profile_id: &str,
    profile_directory: &Path,
    world_name: &str,
    pid: u32,
    java_path: Option<&Path>,
    sampled_at_unix: u64,
) -> CoreResult<PerformanceSample> {
    let process = sample_process_metrics(pid)?;
    let jvm = java_path.and_then(|path| sample_jvm_heap(pid, path));
    let disk_usage_bytes = directory_usage_bytes(profile_directory);
    let world_size_bytes = if world_name.is_empty() {
        None
    } else {
        directory_usage_bytes(&profile_directory.join(world_name))
    };
    Ok(PerformanceSample {
        id: 0,
        profile_id: profile_id.to_string(),
        sampled_at_unix,
        cpu_percent: Some(process.cpu_percent),
        rss_bytes: Some(process.rss_bytes),
        jvm_heap_used_bytes: jvm.map(|heap| heap.used_bytes),
        jvm_heap_max_bytes: jvm.map(|heap| heap.max_bytes),
        disk_usage_bytes,
        world_size_bytes,
    })
}

/// Samples process CPU percentage and resident set size using `/bin/ps`.
pub fn sample_process_metrics(pid: u32) -> CoreResult<ProcessMetrics> {
    if pid == 0 {
        return Err(CoreError::Performance(
            "Cannot sample process metrics for PID 0.".into(),
        ));
    }
    let args = ["-o", "%cpu=,rss=", "-p", &pid.to_string()];
    let Some((success, stdout)) =
        run_command_with_timeout(Path::new("/bin/ps"), &args, EXTERNAL_COMMAND_TIMEOUT)
    else {
        return Err(CoreError::Performance(format!(
            "Could not run ps to sample process {pid}."
        )));
    };
    if !success {
        return Err(CoreError::Performance(format!(
            "Process {pid} is not running or could not be sampled."
        )));
    }
    parse_ps_output(&stdout)
}

/// Parses `ps -o %cpu=,rss= -p <pid>` output. macOS reports RSS in KiB.
pub fn parse_ps_output(output: &str) -> CoreResult<ProcessMetrics> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .ok_or_else(|| CoreError::Performance("ps returned no process metrics.".into()))?;
    let mut parts = line.split_whitespace();
    let cpu_raw = parts
        .next()
        .ok_or_else(|| CoreError::Performance("ps output was missing CPU usage.".into()))?;
    let rss_raw = parts
        .next()
        .ok_or_else(|| CoreError::Performance("ps output was missing RSS memory.".into()))?;
    if parts.next().is_some() {
        return Err(CoreError::Performance(format!(
            "ps output had unexpected columns: '{line}'."
        )));
    }
    let cpu_percent = cpu_raw.parse::<f64>().map_err(|_| {
        CoreError::Performance(format!("ps CPU value was not numeric: '{cpu_raw}'."))
    })?;
    if !cpu_percent.is_finite() || cpu_percent < 0.0 {
        return Err(CoreError::Performance(format!(
            "ps CPU value was invalid: '{cpu_raw}'."
        )));
    }
    let rss_kib = rss_raw.parse::<u64>().map_err(|_| {
        CoreError::Performance(format!("ps RSS value was not numeric: '{rss_raw}'."))
    })?;
    Ok(ProcessMetrics {
        cpu_percent,
        rss_bytes: rss_kib.saturating_mul(1024),
    })
}

/// Resolves `jcmd` next to the Java executable used to launch the server.
pub fn jcmd_binary_for(java_path: &Path) -> Option<PathBuf> {
    let sibling = java_path.parent()?.join("jcmd");
    if sibling.is_file() {
        return Some(sibling);
    }
    let canonical = fs::canonicalize(java_path).ok()?;
    let candidate = canonical.parent()?.join("jcmd");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Samples JVM heap usage using `jcmd <pid> GC.heap_info`, returning `None`
/// when `jcmd` is unavailable or its output is not a supported heap format.
pub fn sample_jvm_heap(pid: u32, java_path: &Path) -> Option<JvmHeapMetrics> {
    if pid == 0 {
        return None;
    }
    let jcmd = jcmd_binary_for(java_path)?;
    let pid_arg = pid.to_string();
    let (success, stdout) =
        run_command_with_timeout(&jcmd, &[&pid_arg, "GC.heap_info"], EXTERNAL_COMMAND_TIMEOUT)?;
    if !success {
        return None;
    }
    parse_jcmd_heap_info(&stdout)
}

/// Parses `jcmd <pid> GC.heap_info` output for G1 and single-line heap
/// summaries. Returns `None` rather than guessing for unsupported layouts.
pub fn parse_jcmd_heap_info(output: &str) -> Option<JvmHeapMetrics> {
    let lower = output.to_ascii_lowercase();
    // Prefer the G1 summary line printed by default on modern JDKs.
    if let Some(index) = lower.find("garbage-first heap") {
        let line = output[index..].lines().next()?;
        let used = parse_byte_size_after(line, "used")?;
        let max = parse_byte_size_after(line, "reserved")
            .or_else(|| parse_byte_size_after(line, "total"))?;
        if max > 0 && used <= max {
            return Some(JvmHeapMetrics {
                used_bytes: used,
                max_bytes: max,
            });
        }
        return None;
    }
    // Fallback for single-line summaries that include both used and
    // reserved/total sizes on one line.
    for line in output.lines() {
        let lower_line = line.to_ascii_lowercase();
        if !lower_line.contains("used") {
            continue;
        }
        let Some(used) = parse_byte_size_after(line, "used") else {
            continue;
        };
        let Some(max) = parse_byte_size_after(line, "reserved")
            .or_else(|| parse_byte_size_after(line, "total"))
        else {
            continue;
        };
        if max > 0 && used <= max {
            return Some(JvmHeapMetrics {
                used_bytes: used,
                max_bytes: max,
            });
        }
    }
    None
}

fn parse_byte_size_after(line: &str, key: &str) -> Option<u64> {
    let lower = line.to_ascii_lowercase();
    let start = lower.find(key)? + key.len();
    let rest = line.get(start..)?.trim_start();
    let bytes = rest.as_bytes();
    let mut digits_end = 0;
    while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
        digits_end += 1;
    }
    if digits_end == 0 {
        return None;
    }
    let value = rest[..digits_end].parse::<u64>().ok()?;
    let unit = rest[digits_end..].chars().next()?.to_ascii_uppercase();
    let multiplier = match unit {
        'B' => 1u64,
        'K' => 1024,
        'M' => 1024 * 1024,
        'G' => 1024 * 1024 * 1024,
        _ => return None,
    };
    value.checked_mul(multiplier)
}

/// Sums regular file sizes below `path` without following symlinks. Returns
/// `None` when the directory does not exist or the scan limit is exceeded so
/// callers do not present partial values as exact usage.
pub fn directory_usage_bytes(path: &Path) -> Option<u64> {
    if !path.is_dir() {
        return None;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).ok()?;
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            seen += 1;
            if seen > MAX_DISK_SCAN_ENTRIES {
                return None;
            }
            let path = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Some(total)
}

fn run_command_with_timeout(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Option<(bool, String)> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    use std::io::Read as _;
                    let _ = pipe.read_to_string(&mut stdout);
                }
                return Some((status.success(), stdout));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// One parsed Spark TPS/tick-duration update. Fields absent from the update
/// remain `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SparkMetricUpdate {
    pub tps_5s: Option<f64>,
    pub tps_10s: Option<f64>,
    pub tps_1m: Option<f64>,
    pub tps_5m: Option<f64>,
    pub tps_15m: Option<f64>,
    pub tick_min_ms_1m: Option<f64>,
    pub tick_median_ms_1m: Option<f64>,
    pub tick_p95_ms_1m: Option<f64>,
    pub tick_max_ms_1m: Option<f64>,
}

impl SparkMetricUpdate {
    pub fn is_empty(&self) -> bool {
        self.tps_5s.is_none()
            && self.tps_10s.is_none()
            && self.tps_1m.is_none()
            && self.tps_5m.is_none()
            && self.tps_15m.is_none()
            && self.tick_min_ms_1m.is_none()
            && self.tick_median_ms_1m.is_none()
            && self.tick_p95_ms_1m.is_none()
            && self.tick_max_ms_1m.is_none()
    }
}

/// Stateful parser for Spark `/spark tps` output delivered through server log
/// lines. Spark prints a header line followed by a values line for both TPS
/// and (when supported) tick durations.
#[derive(Debug, Clone, Default)]
pub struct SparkParser {
    awaiting_tps_labels: Option<Vec<String>>,
    awaiting_durations: bool,
}

impl SparkParser {
    pub fn feed(&mut self, raw_line: &str) -> Option<SparkMetricUpdate> {
        let cleaned = clean_log_line(raw_line);
        if cleaned.is_empty() {
            return None;
        }
        let lower = cleaned.to_ascii_lowercase();

        if let Some(header_index) = lower.find("tps from last") {
            let mut update = SparkMetricUpdate::default();
            let after_header = &cleaned[header_index + "tps from last".len()..];
            if let Some((labels_part, values_part)) = after_header.split_once(':') {
                let labels = parse_tps_labels(labels_part);
                if !labels.is_empty() {
                    if let Some(parsed) = parse_tps_values(values_part, &labels) {
                        update.tps_5s = parsed.tps_5s;
                        update.tps_10s = parsed.tps_10s;
                        update.tps_1m = parsed.tps_1m;
                        update.tps_5m = parsed.tps_5m;
                        update.tps_15m = parsed.tps_15m;
                        self.awaiting_tps_labels = None;
                        if !update.is_empty() {
                            return Some(update);
                        }
                    } else {
                        self.awaiting_tps_labels = Some(labels);
                        self.awaiting_durations = false;
                    }
                }
            }
            return None;
        }

        if lower.contains("tick durations") && lower.contains("from last") {
            let update = if let Some((_, values_part)) = cleaned.split_once(':') {
                parse_tick_durations_update(values_part)
            } else {
                SparkMetricUpdate::default()
            };
            if !update.is_empty() {
                self.awaiting_durations = false;
                return Some(update);
            }
            self.awaiting_durations = true;
            self.awaiting_tps_labels = None;
            return None;
        }

        if let Some(labels) = self.awaiting_tps_labels.take() {
            if let Some(parsed) = parse_tps_values(&cleaned, &labels) {
                let mut update = SparkMetricUpdate::default();
                update.tps_5s = parsed.tps_5s;
                update.tps_10s = parsed.tps_10s;
                update.tps_1m = parsed.tps_1m;
                update.tps_5m = parsed.tps_5m;
                update.tps_15m = parsed.tps_15m;
                if !update.is_empty() {
                    return Some(update);
                }
            }
            return None;
        }

        if self.awaiting_durations {
            self.awaiting_durations = false;
            let update = parse_tick_durations_update(&cleaned);
            if !update.is_empty() {
                return Some(update);
            }
        }
        None
    }
}

/// Convenience parser for a value line against a fixed TPS label list.
fn parse_tps_values(line: &str, labels: &[String]) -> Option<SparkMetricUpdate> {
    let numbers = extract_numbers(line);
    if numbers.len() != labels.len() {
        return None;
    }
    let mut update = SparkMetricUpdate::default();
    for (label, value) in labels.iter().zip(numbers) {
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        match label.as_str() {
            "5s" => update.tps_5s = Some(value),
            "10s" => update.tps_10s = Some(value),
            "1m" => update.tps_1m = Some(value),
            "5m" => update.tps_5m = Some(value),
            "15m" => update.tps_15m = Some(value),
            _ => {}
        }
    }
    if update.is_empty() {
        None
    } else {
        Some(update)
    }
}

fn parse_tps_labels(input: &str) -> Vec<String> {
    input
        .split(',')
        .filter_map(|part| {
            let label = part.trim().to_ascii_lowercase();
            match label.as_str() {
                "5s" | "10s" | "1m" | "5m" | "15m" => Some(label),
                _ => None,
            }
        })
        .collect()
}

fn parse_tick_durations_update(line: &str) -> SparkMetricUpdate {
    let mut update = SparkMetricUpdate::default();
    let mut groups = Vec::new();
    for segment in line.split(';') {
        let parts: Vec<&str> = segment.split('/').collect();
        if parts.len() != 4 {
            continue;
        }
        let mut values = [0.0f64; 4];
        let mut valid = true;
        for (index, part) in parts.iter().enumerate() {
            let Some(value) = extract_numbers(part).into_iter().next() else {
                valid = false;
                break;
            };
            if !value.is_finite() || value < 0.0 {
                valid = false;
                break;
            }
            values[index] = value;
        }
        if valid {
            groups.push(values);
        }
    }
    // Spark reports 10s and 1m groups; older/other versions may report one
    // group. Use the last group as the most recent summary.
    let Some(group) = groups.last() else {
        return update;
    };
    update.tick_min_ms_1m = Some(group[0]);
    update.tick_median_ms_1m = Some(group[1]);
    update.tick_p95_ms_1m = Some(group[2]);
    update.tick_max_ms_1m = Some(group[3]);
    update
}

fn extract_numbers(input: &str) -> Vec<f64> {
    let mut values = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let starts_number = ch.is_ascii_digit()
            || ((ch == '-' || ch == '+') && chars.get(index + 1).is_some_and(char::is_ascii_digit));
        if !starts_number {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        let mut seen_dot = false;
        while index < chars.len() {
            let c = chars[index];
            if c.is_ascii_digit() {
                index += 1;
            } else if c == '.' && !seen_dot {
                seen_dot = true;
                index += 1;
            } else {
                break;
            }
        }
        let token: String = chars[start..index].iter().collect();
        if let Ok(value) = token.parse::<f64>() {
            values.push(value);
        }
    }
    values
}

fn clean_log_line(raw_line: &str) -> String {
    let stripped_ansi = strip_ansi(raw_line);
    let stripped_formatting = strip_minecraft_formatting(&stripped_ansi);
    let trimmed = stripped_formatting.trim();
    let message = if let Some((_, tail)) = trimmed.rsplit_once("]: ") {
        tail.trim()
    } else {
        trimmed
    };
    strip_leading_bracket_tags(message).trim().to_string()
}

fn strip_ansi(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            output.push(ch);
        }
    }
    output
}

fn strip_minecraft_formatting(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '§' {
            let _ = chars.next();
        } else {
            output.push(ch);
        }
    }
    output
}

fn strip_leading_bracket_tags(mut input: &str) -> &str {
    loop {
        let trimmed = input.trim_start();
        if !trimmed.starts_with('[') {
            return trimmed;
        }
        let Some(end) = trimmed.find(']') else {
            return trimmed;
        };
        // Only strip short tag-like prefixes such as `[Spark]` or `[⚡]`.
        let tag = &trimmed[1..end];
        if tag.len() <= 24 && !tag.contains('[') {
            input = &trimmed[end + 1..];
        } else {
            return trimmed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "minekamp-performance-test-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn parses_ps_output_and_rejects_invalid_values() {
        let parsed = parse_ps_output("  12.5  43552\n").unwrap();
        assert_eq!(parsed.cpu_percent, 12.5);
        assert_eq!(parsed.rss_bytes, 43552 * 1024);
        assert!(parse_ps_output("").is_err());
        assert!(parse_ps_output("abc 123").is_err());
        assert!(parse_ps_output("20.0").is_err());
        assert!(parse_ps_output("20.0 123 extra").is_err());
        assert!(parse_ps_output("-1.0 123").is_err());
    }

    #[test]
    fn parses_jcmd_g1_heap_formats_without_guessing() {
        let modern = "92430:\ngarbage-first heap   total reserved 65536K, committed 10240K, used 3543K [0x000000047c000000, 0x0000000480000000)\n region size 1M, 1 eden (1M)\n";
        let heap = parse_jcmd_heap_info(modern).unwrap();
        assert_eq!(heap.used_bytes, 3543 * 1024);
        assert_eq!(heap.max_bytes, 65536 * 1024);

        let older = "123:\ngarbage-first heap   total 262144K, used 12345K [0x0, 0x1)\n";
        let heap = parse_jcmd_heap_info(older).unwrap();
        assert_eq!(heap.used_bytes, 12345 * 1024);
        assert_eq!(heap.max_bytes, 262144 * 1024);

        assert!(parse_jcmd_heap_info("no heap information").is_none());
        assert!(parse_jcmd_heap_info("garbage-first heap total 10K, used 20K").is_none());
    }

    #[test]
    fn spark_parser_reads_tps_and_tick_duration_lines() {
        let mut parser = SparkParser::default();
        let header = "[12:00:00] [Server thread/INFO]: [Spark] TPS from last 5s, 10s, 1m, 5m, 15m:";
        assert!(parser.feed(header).is_none());
        let values = "[12:00:00] [Server thread/INFO]: [Spark]  *20.0, 19.5, 19.8, 19.9, 20.0";
        let update = parser.feed(values).unwrap();
        assert_eq!(update.tps_5s, Some(20.0));
        assert_eq!(update.tps_10s, Some(19.5));
        assert_eq!(update.tps_1m, Some(19.8));
        assert_eq!(update.tps_5m, Some(19.9));
        assert_eq!(update.tps_15m, Some(20.0));
        assert!(update.tick_median_ms_1m.is_none());

        let durations_header = "Tick durations (min/med/95%ile/max ms) from last 10s, 1m:";
        assert!(parser.feed(durations_header).is_none());
        let durations_values = " 1.1/2.0/3.0/5.5;  1.2/2.1/3.4/6.0";
        let update = parser.feed(durations_values).unwrap();
        assert_eq!(update.tick_min_ms_1m, Some(1.2));
        assert_eq!(update.tick_median_ms_1m, Some(2.1));
        assert_eq!(update.tick_p95_ms_1m, Some(3.4));
        assert_eq!(update.tick_max_ms_1m, Some(6.0));
        assert!(update.tps_1m.is_none());
        assert!(parser.feed("unrelated line").is_none());
    }

    #[test]
    fn spark_parser_handles_older_four_value_tps_output_and_rejects_junk() {
        let mut parser = SparkParser::default();
        assert!(parser.feed("TPS from last 5s, 1m, 5m, 15m:").is_none());
        let update = parser.feed("20.0, 19.0, 18.0, 17.5").unwrap();
        assert_eq!(update.tps_5s, Some(20.0));
        assert_eq!(update.tps_10s, None);
        assert_eq!(update.tps_1m, Some(19.0));
        assert_eq!(update.tps_5m, Some(18.0));
        assert_eq!(update.tps_15m, Some(17.5));
        assert!(parser.feed("20.0, 19.0, 18.0").is_none());
        assert!(parser.feed("not spark at all").is_none());
    }

    #[test]
    fn directory_usage_sums_regular_files_without_following_symlinks() {
        let root = temp_dir("disk");
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("a.bin"), vec![0u8; 100]).unwrap();
        fs::write(root.join("nested/b.bin"), vec![0u8; 250]).unwrap();
        assert_eq!(directory_usage_bytes(&root), Some(350));
        assert_eq!(directory_usage_bytes(&root.join("missing")), None);
        let _ = fs::remove_dir_all(&root);
    }
}
