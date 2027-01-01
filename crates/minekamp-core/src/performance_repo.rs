//! SQLite persistence for performance samples and tick metric history.

use rusqlite::params;

use crate::error::{CoreError, CoreResult};
use crate::performance::{PerformanceSample, TickMetrics};
use crate::storage::{Database, storage_error};

impl Database {
    /// Records one live performance sample and returns its row id.
    pub fn record_performance_sample(&self, sample: &PerformanceSample) -> CoreResult<i64> {
        if sample.profile_id.is_empty() {
            return Err(CoreError::Validation(
                "Performance sample requires a profile id.".into(),
            ));
        }
        self.connection
            .execute(
                "INSERT INTO performance_samples (
                    profile_id, sampled_at_unix, cpu_percent, rss_bytes,
                    jvm_heap_used_bytes, jvm_heap_max_bytes,
                    disk_usage_bytes, world_size_bytes
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    sample.profile_id,
                    sample.sampled_at_unix as i64,
                    sample.cpu_percent,
                    sample.rss_bytes.map(|value| value as i64),
                    sample.jvm_heap_used_bytes.map(|value| value as i64),
                    sample.jvm_heap_max_bytes.map(|value| value as i64),
                    sample.disk_usage_bytes.map(|value| value as i64),
                    sample.world_size_bytes.map(|value| value as i64),
                ],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Lists a profile's performance samples newest first.
    pub fn list_performance_samples(
        &self,
        profile_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<PerformanceSample>> {
        let limit = limit.clamp(1, 10_000) as i64;
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, sampled_at_unix, cpu_percent, rss_bytes,
                        jvm_heap_used_bytes, jvm_heap_max_bytes,
                        disk_usage_bytes, world_size_bytes
                 FROM performance_samples
                 WHERE profile_id = ?1
                 ORDER BY sampled_at_unix DESC, id DESC
                 LIMIT ?2",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id, limit], row_to_sample)
            .map_err(storage_error)?;
        let mut samples = Vec::new();
        for row in rows {
            samples.push(row.map_err(storage_error)?);
        }
        Ok(samples)
    }

    /// Deletes samples older than the newest `keep` entries for a profile.
    pub fn prune_performance_samples(&self, profile_id: &str, keep: usize) -> CoreResult<usize> {
        let keep = keep.max(1) as i64;
        let affected = self
            .connection
            .execute(
                "DELETE FROM performance_samples
                 WHERE profile_id = ?1
                   AND id NOT IN (
                       SELECT id FROM performance_samples
                       WHERE profile_id = ?1
                       ORDER BY sampled_at_unix DESC, id DESC
                       LIMIT ?2
                   )",
                params![profile_id, keep],
            )
            .map_err(storage_error)?;
        Ok(affected)
    }

    /// Records one parsed TPS/tick-duration measurement.
    pub fn record_tick_metrics(&self, metrics: &TickMetrics) -> CoreResult<i64> {
        if metrics.profile_id.is_empty() {
            return Err(CoreError::Validation(
                "Tick metrics require a profile id.".into(),
            ));
        }
        if metrics.source.trim().is_empty() {
            return Err(CoreError::Validation(
                "Tick metrics require a measurement source.".into(),
            ));
        }
        self.connection
            .execute(
                "INSERT INTO tick_metrics (
                    profile_id, recorded_at_unix, tps_5s, tps_10s, tps_1m,
                    tps_5m, tps_15m, tick_min_ms_1m, tick_median_ms_1m,
                    tick_p95_ms_1m, tick_max_ms_1m, source
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    metrics.profile_id,
                    metrics.recorded_at_unix as i64,
                    metrics.tps_5s,
                    metrics.tps_10s,
                    metrics.tps_1m,
                    metrics.tps_5m,
                    metrics.tps_15m,
                    metrics.tick_min_ms_1m,
                    metrics.tick_median_ms_1m,
                    metrics.tick_p95_ms_1m,
                    metrics.tick_max_ms_1m,
                    metrics.source,
                ],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Lists a profile's tick metric records newest first.
    pub fn list_tick_metrics(
        &self,
        profile_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<TickMetrics>> {
        let limit = limit.clamp(1, 10_000) as i64;
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, recorded_at_unix, tps_5s, tps_10s,
                        tps_1m, tps_5m, tps_15m, tick_min_ms_1m,
                        tick_median_ms_1m, tick_p95_ms_1m, tick_max_ms_1m, source
                 FROM tick_metrics
                 WHERE profile_id = ?1
                 ORDER BY recorded_at_unix DESC, id DESC
                 LIMIT ?2",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id, limit], row_to_tick_metrics)
            .map_err(storage_error)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(storage_error)?);
        }
        Ok(records)
    }

    /// Deletes tick metric records older than the newest `keep` entries.
    pub fn prune_tick_metrics(&self, profile_id: &str, keep: usize) -> CoreResult<usize> {
        let keep = keep.max(1) as i64;
        let affected = self
            .connection
            .execute(
                "DELETE FROM tick_metrics
                 WHERE profile_id = ?1
                   AND id NOT IN (
                       SELECT id FROM tick_metrics
                       WHERE profile_id = ?1
                       ORDER BY recorded_at_unix DESC, id DESC
                       LIMIT ?2
                   )",
                params![profile_id, keep],
            )
            .map_err(storage_error)?;
        Ok(affected)
    }
}

fn opt_u64(value: Option<i64>) -> Option<u64> {
    value.and_then(|inner| u64::try_from(inner).ok())
}

fn row_to_sample(row: &rusqlite::Row<'_>) -> rusqlite::Result<PerformanceSample> {
    let sampled: i64 = row.get(2)?;
    Ok(PerformanceSample {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        sampled_at_unix: u64::try_from(sampled).unwrap_or(0),
        cpu_percent: row.get(3)?,
        rss_bytes: opt_u64(row.get(4)?),
        jvm_heap_used_bytes: opt_u64(row.get(5)?),
        jvm_heap_max_bytes: opt_u64(row.get(6)?),
        disk_usage_bytes: opt_u64(row.get(7)?),
        world_size_bytes: opt_u64(row.get(8)?),
    })
}

fn row_to_tick_metrics(row: &rusqlite::Row<'_>) -> rusqlite::Result<TickMetrics> {
    let recorded: i64 = row.get(2)?;
    Ok(TickMetrics {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        recorded_at_unix: u64::try_from(recorded).unwrap_or(0),
        tps_5s: row.get(3)?,
        tps_10s: row.get(4)?,
        tps_1m: row.get(5)?,
        tps_5m: row.get(6)?,
        tps_15m: row.get(7)?,
        tick_min_ms_1m: row.get(7 + 1)?,
        tick_median_ms_1m: row.get(9)?,
        tick_p95_ms_1m: row.get(10)?,
        tick_max_ms_1m: row.get(11)?,
        source: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(sampled_at_unix: u64) -> PerformanceSample {
        PerformanceSample {
            id: 0,
            profile_id: "p1".into(),
            sampled_at_unix,
            cpu_percent: Some(12.5),
            rss_bytes: Some(64 * 1024 * 1024),
            jvm_heap_used_bytes: Some(32 * 1024 * 1024),
            jvm_heap_max_bytes: Some(128 * 1024 * 1024),
            disk_usage_bytes: Some(1024),
            world_size_bytes: Some(512),
        }
    }

    fn tick(recorded_at_unix: u64, source: &str) -> TickMetrics {
        TickMetrics {
            id: 0,
            profile_id: "p1".into(),
            recorded_at_unix,
            tps_1m: Some(19.8),
            tps_5m: Some(19.9),
            tps_15m: Some(20.0),
            tick_min_ms_1m: Some(1.2),
            tick_median_ms_1m: Some(2.1),
            tick_p95_ms_1m: Some(3.4),
            tick_max_ms_1m: Some(6.0),
            source: source.into(),
            ..TickMetrics::new("p1", recorded_at_unix)
        }
    }

    #[test]
    fn performance_samples_roundtrip_and_prune() {
        let db = Database::open_in_memory().unwrap();
        for at in 1..=4 {
            db.record_performance_sample(&sample(at)).unwrap();
        }
        let samples = db.list_performance_samples("p1", 10).unwrap();
        assert_eq!(samples.len(), 4);
        assert_eq!(samples[0].sampled_at_unix, 4);
        assert_eq!(samples[0].cpu_percent, Some(12.5));
        assert_eq!(samples[0].rss_bytes, Some(64 * 1024 * 1024));
        assert_eq!(samples[0].jvm_heap_max_bytes, Some(128 * 1024 * 1024));
        assert!(db.list_performance_samples("p2", 10).unwrap().is_empty());

        assert_eq!(db.prune_performance_samples("p1", 2).unwrap(), 2);
        let remaining = db.list_performance_samples("p1", 10).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].sampled_at_unix, 4);
        assert_eq!(remaining[1].sampled_at_unix, 3);

        let mut invalid = sample(10);
        invalid.profile_id.clear();
        assert!(db.record_performance_sample(&invalid).is_err());
    }

    #[test]
    fn tick_metrics_roundtrip_and_prune() {
        let db = Database::open_in_memory().unwrap();
        for at in 1..=4 {
            db.record_tick_metrics(&tick(at, "spark")).unwrap();
        }
        let records = db.list_tick_metrics("p1", 10).unwrap();
        assert_eq!(records.len(), 4);
        assert_eq!(records[0].recorded_at_unix, 4);
        assert_eq!(records[0].tps_1m, Some(19.8));
        assert_eq!(records[0].tick_median_ms_1m, Some(2.1));
        assert_eq!(records[0].source, "spark");
        assert!(db.list_tick_metrics("p2", 10).unwrap().is_empty());

        assert_eq!(db.prune_tick_metrics("p1", 2).unwrap(), 2);
        let remaining = db.list_tick_metrics("p1", 10).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].recorded_at_unix, 4);

        let mut invalid = tick(10, "spark");
        invalid.source.clear();
        assert!(db.record_tick_metrics(&invalid).is_err());
    }
}
