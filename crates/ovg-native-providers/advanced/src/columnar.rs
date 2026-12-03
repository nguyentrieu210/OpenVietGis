//! Fixed, bounded point analytics candidate. No arbitrary SQL, file paths,
//! external tables, or network access can be supplied by a caller.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use datafusion::arrow::{
    array::{Array, Float64Array, Int64Array},
    datatypes::{DataType, Field, Schema},
    record_batch::RecordBatch,
};
use datafusion::datasource::MemTable;
use datafusion::execution::runtime_env::RuntimeEnvBuilder;
use datafusion::prelude::{SessionConfig, SessionContext};

use crate::Result;
use ovg_native_providers::analytics::{validate_points, Summary};

const BATCH_ROWS: usize = 8192;
const QUERY_MEMORY: usize = 128 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
const CANCEL_POLL: Duration = Duration::from_millis(20);

pub fn summarize_columnar(
    points: &[[f64; 2]],
    spatial: bool,
    cancel: &AtomicBool,
) -> Result<Summary> {
    validate_points(points)?;
    // The canonical Tauri caller invokes this synchronous provider on a
    // bounded blocking worker, never inside the async UI runtime.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|_| "COLUMNAR_RUNTIME")?;
    runtime.block_on(async {
        let deadline = Instant::now() + TIMEOUT;
        let mut query = std::pin::pin!(summarize(points, spatial));
        loop {
            // Returning drops the query and its runtime, aborting DataFusion tasks.
            if cancel.load(Ordering::Acquire) {
                return Err("CANCELLED");
            }
            if let Ok(done) = tokio::time::timeout(CANCEL_POLL, &mut query).await {
                return done;
            }
            if Instant::now() >= deadline {
                return Err("COLUMNAR_TIMEOUT");
            }
        }
    })
}

async fn summarize(points: &[[f64; 2]], spatial: bool) -> Result<Summary> {
    let env = RuntimeEnvBuilder::new()
        .with_memory_limit(QUERY_MEMORY, 1.0)
        .build()
        .map_err(|_| "COLUMNAR_MEMORY")?;
    let ctx = SessionContext::new_with_config_rt(
        SessionConfig::new()
            .with_target_partitions(2)
            .with_batch_size(BATCH_ROWS),
        Arc::new(env),
    );
    if spatial {
        geodatafusion::register(&ctx);
    }
    let schema = Arc::new(Schema::new(vec![
        Field::new("x", DataType::Float64, false),
        Field::new("y", DataType::Float64, false),
    ]));
    let mut batches = Vec::new();
    for chunk in points.chunks(BATCH_ROWS) {
        let x = Float64Array::from_iter_values(chunk.iter().map(|p| p[0]));
        let y = Float64Array::from_iter_values(chunk.iter().map(|p| p[1]));
        batches.push(
            RecordBatch::try_new(schema.clone(), vec![Arc::new(x), Arc::new(y)])
                .map_err(|_| "COLUMNAR_BATCH")?,
        );
    }
    let table = MemTable::try_new(schema, vec![batches]).map_err(|_| "COLUMNAR_TABLE")?;
    ctx.register_table("points", Arc::new(table))
        .map_err(|_| "COLUMNAR_TABLE")?;
    // Fixed plan, preserving the existing point summary contract.
    let sql = if spatial {
        "SELECT count(*), min(ST_X(ST_Point(x,y))), min(ST_Y(ST_Point(x,y))), \
         max(ST_X(ST_Point(x,y))), max(ST_Y(ST_Point(x,y))) FROM points"
    } else {
        "SELECT count(*), min(x), min(y), max(x), max(y) FROM points"
    };
    let batches = ctx
        .sql(sql)
        .await
        .map_err(|_| "COLUMNAR_PLAN")?
        .collect()
        .await
        .map_err(|_| "COLUMNAR_QUERY")?;
    if batches.len() != 1 || batches[0].num_rows() != 1 || batches[0].num_columns() != 5 {
        return Err("COLUMNAR_RESULT");
    }
    let row = &batches[0];
    let count = row
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or("COLUMNAR_RESULT")?;
    if count.is_null(0) {
        return Err("COLUMNAR_RESULT");
    }
    let count = u64::try_from(count.value(0)).map_err(|_| "COLUMNAR_RESULT")?;
    if count != points.len() as u64 {
        return Err("COLUMNAR_RESULT");
    }
    let number = |i: usize| -> Result<Option<f64>> {
        let col = row
            .column(i)
            .as_any()
            .downcast_ref::<Float64Array>()
            .ok_or("COLUMNAR_RESULT")?;
        Ok((!col.is_null(0)).then(|| col.value(0)))
    };
    Ok(Summary {
        count,
        min_x: number(1)?,
        min_y: number(2)?,
        max_x: number(3)?,
        max_y: number(4)?,
        spatial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_summary_and_spatial_parity() {
        let points = [[105.125, -20.25], [-180., 30.], [1.5, 2.5]];
        for spatial in [false, true] {
            let s = summarize_columnar(&points, spatial, &AtomicBool::new(false)).unwrap();
            assert_eq!(
                (s.count, s.min_x, s.min_y, s.max_x, s.max_y, s.spatial),
                (
                    3,
                    Some(-180.),
                    Some(-20.25),
                    Some(105.125),
                    Some(30.),
                    spatial
                )
            );
        }
    }

    #[test]
    fn null_extrema_for_empty_and_invalid_input_denied() {
        let live = AtomicBool::new(false);
        let s = summarize_columnar(&[], false, &live).unwrap();
        assert_eq!((s.count, s.min_x, s.max_y), (0, None, None));
        assert!(summarize_columnar(&[[f64::NAN, 0.]], false, &live).is_err());
        assert!(summarize_columnar(&vec![[0., 0.]; 100_001], false, &live).is_err());
    }

    #[test]
    fn multiple_batches_and_reference_reduction() {
        let points: Vec<_> = (0..100_000)
            .map(|n| [n as f64 / 1000., -(n as f64)])
            .collect();
        let start = std::time::Instant::now();
        let s = summarize_columnar(&points, false, &AtomicBool::new(false)).unwrap();
        eprintln!("100000 point candidate wall time: {:?}", start.elapsed());
        assert_eq!(
            (s.count, s.min_x, s.max_x, s.min_y, s.max_y),
            (100_000, Some(0.), Some(99.999), Some(-99999.), Some(0.))
        );
    }
}
