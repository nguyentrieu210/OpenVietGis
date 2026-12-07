//! Project activity history: committed edits merged with review events, keyset paged.

use ovg_core::timestamp::Timestamp;
use ovg_core::AppError;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::postgres::PgListener;
use sqlx::{Postgres, Row, Transaction};
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

use crate::DbPool;

const EDIT_ACTIVITY: &str = "
    SELECT cs.id, cs.actor_type::text AS actor_type, cs.actor_id,
        cs.actor_display_snapshot::text AS actor_display,
        CASE WHEN cs.status='reverted' THEN 'changeset.reverted'
             ELSE 'changeset.committed' END AS event_kind,
        'changeset' AS resource_type, cs.id AS resource_id,
        cs.resulting_content_revision::text AS revision_ref, cs.summary::text AS summary,
        jsonb_build_object('source_id', cs.source_id,
            'changeset_id', cs.id, 'base_content_revision', cs.base_content_revision,
            'operation_count', cs.operation_count,
            'reverted_from_changeset_id', cs.reverted_from_changeset_id) AS metadata,
        cs.created_at, 1 AS stream
    FROM editing.changesets cs
    JOIN spatial.data_sources src ON src.organization_id=cs.organization_id
        AND src.project_id=cs.project_id AND src.id=cs.source_id
    WHERE cs.organization_id=$1 AND cs.project_id=$2
        AND cs.status IN ('committed','reverted') AND cs.created_at<=$3";

const REVIEW_ACTIVITY: &str = "
    SELECT a.id, a.actor_type::text AS actor_type, a.actor_id,
        a.actor_display::text AS actor_display, a.event_kind::text AS event_kind,
        a.resource_type::text AS resource_type, a.resource_id,
        a.revision_ref::text AS revision_ref, a.summary::text AS summary, a.metadata,
        a.created_at, 0 AS stream
    FROM collaboration.activities a
    JOIN collaboration.change_reviews r ON r.organization_id=a.organization_id
        AND r.project_id=a.project_id AND r.id=a.resource_id
        AND r.content_revision=a.revision_ref
    JOIN editing.changesets cs ON cs.organization_id=r.organization_id
        AND cs.project_id=r.project_id AND cs.id=r.changeset_id
        AND cs.source_id=r.source_id AND cs.resulting_content_revision=r.content_revision
    JOIN spatial.data_sources src ON src.organization_id=cs.organization_id
        AND src.project_id=cs.project_id AND src.id=cs.source_id
    WHERE a.organization_id=$1 AND a.project_id=$2
        AND a.resource_type='change_review'
        AND a.event_kind IN ('review.requested','review.commented',
                             'review.approved','review.changes_requested')
        AND a.created_at<=$3";

/// Keyset position: `(created_at, stream, id)` of the last row already delivered.
#[derive(Debug, Clone, Copy)]
pub struct ActivityPosition {
    pub created_at: Timestamp,
    pub stream: i32,
    pub id: Uuid,
}

pub struct Activity {
    pub position: ActivityPosition,
    pub wire: Value,
}

/// Rows at or before `cutoff`, newest first, at most `limit + 1` (lookahead).
/// `Ok(None)` means the continuation boundary is not visible in the current scope.
pub async fn list_activities(
    tx: &mut Transaction<'_, Postgres>,
    organization: Uuid,
    project: Uuid,
    cutoff: Timestamp,
    after: Option<ActivityPosition>,
    limit: i64,
) -> Result<Option<Vec<Activity>>, AppError> {
    sqlx::query("SELECT set_config('statement_timeout','2000ms',true)")
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;

    let (mut edit, mut review) = (EDIT_ACTIVITY.to_owned(), REVIEW_ACTIVITY.to_owned());
    if let Some(after) = after {
        // A forged or stale boundary has no authority independent of scoped history.
        let boundary = if after.stream == 1 {
            format!("{edit} AND cs.id=$6 AND cs.created_at=$4")
        } else {
            format!("{review} AND a.id=$6 AND a.created_at=$4")
        };
        let probe = format!("SELECT 1 FROM ({boundary}) AS boundary LIMIT 1");
        let visible = sqlx::query(&probe)
            .bind(organization)
            .bind(project)
            .bind(cutoff)
            .bind(after.created_at)
            .bind(after.stream)
            .bind(after.id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(unavailable)?;
        if visible.is_none() {
            return Ok(None);
        }
        edit.push_str(" AND (cs.created_at,1,cs.id)<($4,$5,$6)");
        review.push_str(" AND (a.created_at,0,a.id)<($4,$5,$6)");
    }
    // Each branch returns a bounded lookahead; the merge is at most 2*(limit+1) rows.
    let order = " ORDER BY created_at DESC, stream DESC, id DESC LIMIT $7";
    let sql = format!("({edit}{order}) UNION ALL ({review}{order}){order}");
    let after = after.unwrap_or(ActivityPosition {
        created_at: cutoff,
        stream: 0,
        id: Uuid::nil(),
    });
    let rows = sqlx::query(&sql)
        .bind(organization)
        .bind(project)
        .bind(cutoff)
        .bind(after.created_at)
        .bind(after.stream)
        .bind(after.id)
        .bind(limit + 1)
        .fetch_all(&mut **tx)
        .await
        .map_err(unavailable)?;

    rows.iter()
        .map(|row| -> Result<Activity, AppError> {
            let id: Uuid = row.try_get("id").map_err(unavailable)?;
            let created_at: Timestamp = row.try_get("created_at").map_err(unavailable)?;
            let revision_ref: Option<String> = row.try_get("revision_ref").map_err(unavailable)?;
            let wire = json!({
                "id": id,
                "actor_type": row.try_get::<String, _>("actor_type").map_err(unavailable)?,
                "actor_id": row.try_get::<Uuid, _>("actor_id").map_err(unavailable)?,
                "actor_display": row.try_get::<String, _>("actor_display").map_err(unavailable)?,
                "event_kind": row.try_get::<String, _>("event_kind").map_err(unavailable)?,
                "resource_type": row.try_get::<String, _>("resource_type").map_err(unavailable)?,
                "resource_id": row.try_get::<Uuid, _>("resource_id").map_err(unavailable)?,
                // Python maps an empty revision reference to None.
                "revision_ref": revision_ref.filter(|value| !value.is_empty()),
                "summary": row.try_get::<String, _>("summary").map_err(unavailable)?,
                "metadata": row.try_get::<Value, _>("metadata").map_err(unavailable)?,
                "created_at": isoformat(created_at),
            });
            Ok(Activity {
                position: ActivityPosition {
                    created_at,
                    stream: row.try_get("stream").map_err(unavailable)?,
                    id,
                },
                wire,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()
        .map(Some)
}

/// Channels the API streams use; the shared connection LISTENs on all of them.
const CHANNELS: [&str; 2] = ["ovg_team_collaboration", "ovg_chat"];
/// Every process pings this channel through its request pool. A half-open connection never
/// errors, so one that delivers nothing, not even a ping, for `QUIET_LIMIT` counts as lost.
const PING_CHANNEL: &str = "ovg_notice_hub_ping";
const PING_EVERY: Duration = Duration::from_secs(30);
const QUIET_LIMIT: Duration = Duration::from_secs(90);
/// Longest a stream waits for the shared connection to start.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// After a failed start, new streams fail at once for this long instead of queueing to retry.
const RETRY_AFTER: Duration = Duration::from_secs(3);
/// Notices a stream may fall behind before it must end so its client refreshes.
// shortcut: one backlog for every channel and tenant of the process; give each stream its own
// if busy tenants start ending other tenants' streams.
const BACKLOG: usize = 4096;

type Notice = (Arc<str>, Arc<str>);

/// One dedicated LISTEN connection per API process, shared by every stream, instead of one
/// connection per open stream. The first subscriber starts it. If the connection is lost, every
/// subscription ends (clients reconnect and refresh) and the next subscriber starts a new one.
#[derive(Clone, Default)]
pub struct NoticeHub(Arc<Mutex<Hub>>);

#[derive(Default)]
struct Hub {
    live: Option<Live>,
    failed_at: Option<Instant>,
}

struct Live {
    /// Never read: kept to hand out new receivers. Closed once the pump has ended.
    notices: broadcast::Receiver<Notice>,
    pump: tokio::task::JoinHandle<()>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.pump.abort();
    }
}

impl NoticeHub {
    /// Subscribe to `channel`. LISTEN is already active when this returns, so a read made after
    /// it cannot miss a change.
    pub async fn listen(
        &self,
        pool: &DbPool,
        channel: &'static str,
    ) -> Result<ChangeListener, AppError> {
        if !CHANNELS.contains(&channel) {
            return Err(AppError::internal(format!("no shared LISTEN on {channel}")));
        }
        let mut hub = self.0.lock().await;
        if let Some(live) = hub.live.as_ref().filter(|live| !live.notices.is_closed()) {
            let notices = live.notices.resubscribe();
            return Ok(ChangeListener { notices, channel });
        }
        if hub.failed_at.is_some_and(|at| at.elapsed() < RETRY_AFTER) {
            return Err(listener_lost());
        }
        let started = tokio::time::timeout(START_TIMEOUT, start(pool))
            .await
            .unwrap_or_else(|_| Err(listener_lost()));
        let started = match started {
            Ok(started) => started,
            Err(error) => {
                hub.failed_at = Some(Instant::now());
                return Err(error);
            }
        };
        let notices = started.notices.resubscribe();
        hub.live = Some(started);
        hub.failed_at = None;
        Ok(ChangeListener { notices, channel })
    }
}

async fn start(pool: &DbPool) -> Result<Live, AppError> {
    // Same runtime-role verification as the request pool.
    let dedicated = pool.dedicated().await.map_err(listener_error)?;
    let mut listener = match PgListener::connect_with(&dedicated).await {
        Ok(listener) => listener,
        Err(error) => {
            dedicated.close().await;
            return Err(listener_error(error));
        }
    };
    // Report a lost connection at once: a silent reconnect would hide the notices it missed.
    listener.eager_reconnect(false);
    let channels = CHANNELS.into_iter().chain([PING_CHANNEL]);
    if let Err(error) = listener.listen_all(channels).await {
        drop(listener);
        dedicated.close().await;
        return Err(listener_error(error));
    }
    let (sender, notices) = broadcast::channel(BACKLOG);
    // Ends with the pump, which holds the only strong sender.
    let alive = sender.downgrade();
    let pings = pool.clone();
    tokio::spawn(async move {
        while alive.upgrade().is_some() {
            let _ = sqlx::query("SELECT pg_notify($1, '')")
                .bind(PING_CHANNEL)
                .execute(pings.inner())
                .await;
            tokio::time::sleep(PING_EVERY).await;
        }
    });
    let pump = tokio::spawn(async move {
        // A lost connection may have dropped notices: end here, which closes every
        // subscription. The listener is never reused after a timeout cancels its read.
        loop {
            let notice = match tokio::time::timeout(QUIET_LIMIT, listener.try_recv()).await {
                Ok(Ok(Some(notice))) => notice,
                Ok(Ok(None)) => {
                    tracing::warn!("shared listener connection lost");
                    break;
                }
                Ok(Err(error)) => {
                    tracing::warn!(%error, "shared listener failed");
                    break;
                }
                Err(_) => {
                    tracing::warn!("shared listener received nothing, not even a ping");
                    break;
                }
            };
            if notice.channel() != PING_CHANNEL {
                let _ = sender.send((notice.channel().into(), notice.payload().into()));
            }
        }
        // Release every subscriber first: closing may wait on a broken socket.
        drop(sender);
        drop(listener);
        dedicated.close().await;
    });
    Ok(Live { notices, pump })
}

/// One stream's view of the shared LISTEN connection, for a single channel.
pub struct ChangeListener {
    notices: broadcast::Receiver<Notice>,
    channel: &'static str,
}

impl ChangeListener {
    /// Next notification payload on this channel. An error once the shared connection is lost
    /// or this stream fell too far behind: either way it may have missed a change.
    pub async fn next(&mut self) -> Result<String, AppError> {
        loop {
            match self.notices.recv().await {
                Ok((channel, payload)) if &*channel == self.channel => {
                    return Ok(payload.to_string())
                }
                Ok(_) => {}
                Err(_) => return Err(listener_lost()),
            }
        }
    }
}

fn listener_lost() -> AppError {
    AppError::service_unavailable("LISTENER_UNAVAILABLE", "listener connection lost")
}

fn listener_error(error: sqlx::Error) -> AppError {
    tracing::warn!(%error, "collaboration listener failed");
    AppError::service_unavailable("LISTENER_UNAVAILABLE", "listener unavailable")
}

/// Python `datetime.isoformat()` of a UTC timestamp.
#[must_use]
pub fn isoformat(time: Timestamp) -> String {
    time.isoformat()
}

fn unavailable(error: sqlx::Error) -> AppError {
    tracing::warn!(%error, "activity read failed");
    AppError::service_unavailable(
        "ACTIVITY_READ_UNAVAILABLE",
        "activity read unavailable; refresh or retry safely",
    )
}

#[cfg(test)]
mod tests {
    use ovg_core::timestamp::Duration;

    use super::*;

    #[test]
    fn isoformat_matches_python() {
        let whole = Timestamp::from_ymd_hms_nano(2026, 11, 26, 1, 2, 3, 0).unwrap();
        assert_eq!(isoformat(whole), "2026-11-26T01:02:03+00:00");
        let micros = whole + Duration::microseconds(450);
        assert_eq!(isoformat(micros), "2026-11-26T01:02:03.000450+00:00");
    }
}
