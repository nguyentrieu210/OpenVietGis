//! The API's streams share one LISTEN connection (`NoticeHub`) instead of opening one each.
//! Needs the isolated SPEC 085 fixture database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL).
use std::time::Duration;

use ovg_storage::collaboration::{ChangeListener, NoticeHub};
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

async fn notify(pool: &DbPool, channel: &str, payload: &str) {
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(channel)
        .bind(payload)
        .execute(pool.inner())
        .await
        .unwrap();
}

/// Next payload this test sent (other tests on the database may notify too).
async fn next_tagged(listener: &mut ChangeListener, tag: &str) -> String {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let payload = listener.next().await.unwrap();
            if payload.contains(tag) {
                return payload;
            }
        }
    })
    .await
    .expect("notice delivered")
}

/// Wait until the shared connection is reported lost.
async fn lost(listener: &mut ChangeListener) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while listener.next().await.is_ok() {}
    })
    .await
    .expect("loss reported");
}

/// Backends of this test's role currently LISTENing on a stream channel.
async fn listening_backends(pool: &DbPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity
         WHERE usename = current_user AND pid <> pg_backend_pid() AND query LIKE 'LISTEN%ovg_chat%'",
    )
    .fetch_one(pool.inner())
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires the isolated SPEC 085 fixture database"]
async fn streams_share_one_listen_connection() {
    assert_eq!(std::env::var("OVG085_TEST_ISOLATED").as_deref(), Ok("1"));
    let url = std::env::var("OVG085_TEST_RUNTIME_URL").expect("fixture runtime URL");
    let pool = DbPool::connect(&url, DbPoolConfig::default())
        .await
        .unwrap();
    let before = listening_backends(&pool).await;

    let hub = NoticeHub::default();
    let mut team = hub.listen(&pool, "ovg_team_collaboration").await.unwrap();
    let mut team_too = hub.listen(&pool, "ovg_team_collaboration").await.unwrap();
    let mut chat = hub.listen(&pool, "ovg_chat").await.unwrap();
    assert_eq!(
        listening_backends(&pool).await,
        before + 1,
        "one shared connection"
    );

    let tag = Uuid::new_v4().simple().to_string();
    let chat_payload = format!("chat-{tag}");
    let team_payload = format!("team-{tag}");
    // Team first: a chat subscriber that also got team notices would see that one first.
    notify(&pool, "ovg_team_collaboration", &team_payload).await;
    notify(&pool, "ovg_chat", &chat_payload).await;

    // Each subscriber sees its own channel only, and every subscriber sees it.
    assert_eq!(next_tagged(&mut chat, &tag).await, chat_payload);
    assert_eq!(next_tagged(&mut team, &tag).await, team_payload);
    assert_eq!(next_tagged(&mut team_too, &tag).await, team_payload);
    assert!(hub.listen(&pool, "ovg_other").await.is_err());

    // Losing the shared connection ends every subscription, and the next subscriber starts
    // a new connection. The runtime role may terminate its own backends.
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
         WHERE usename = current_user AND pid <> pg_backend_pid() AND query LIKE 'LISTEN%ovg_chat%'",
    )
    .execute(pool.inner())
    .await
    .unwrap();
    lost(&mut team).await;
    lost(&mut chat).await;
    let mut chat = hub.listen(&pool, "ovg_chat").await.unwrap();
    let again = format!("again-{tag}");
    notify(&pool, "ovg_chat", &again).await;
    assert_eq!(next_tagged(&mut chat, &tag).await, again);
}
