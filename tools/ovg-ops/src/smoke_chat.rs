//! Native `tools/smoke_org_chat_sse.py` (`smoke-org-chat-sse`): real HTTP smoke of the
//! organisation chat SSE stream. Run it through `run-with-test-database` (it asserts the
//! dedicated test environment) against a running native API.
//!
//! The Python script seeded its own world and served the Python app in-process. The native
//! API is a separate process, so the seeded actors are inputs instead:
//!   OVG_SMOKE_BASE_URL (or OPENVIETGIS_E08_RUST_URL), OVG_SMOKE_ORGANIZATION_ID,
//!   OVG_SMOKE_MEMBER_USER_ID, and for OWNER / MEMBER / OUTSIDER (a non-member of the
//!   organisation) the pair OVG_SMOKE_<ROLE>_SESSION (value of the `ovg_session` cookie)
//!   and OVG_SMOKE_<ROLE>_CSRF (the X-OpenVietGIS-CSRF token).
//!
//! shortcut: seeding stays outside this tool; move it here when the native API exposes a
//! test-world seed command.
//!
//! UNVERIFIED: not compiled or run.

use crate::http_mini;
use crate::testdb::assert_safe_test_target;
use ovg_pyjson::{dumps_with, parse, COMPACT_SORTED, J};
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

type Event = (Option<String>, String, Instant);

#[derive(Clone)]
struct Actor {
    cookie: String,
    csrf: String,
}

impl Actor {
    fn from_env(role: &str) -> Result<Actor, String> {
        let var = |suffix: &str| {
            let name = format!("OVG_SMOKE_{role}_{suffix}");
            std::env::var(&name)
                .ok()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{name} is required"))
        };
        Ok(Actor {
            cookie: format!("ovg_session={}", var("SESSION")?),
            csrf: var("CSRF")?,
        })
    }

    fn headers(&self, json: bool) -> Vec<(&str, &str)> {
        let mut headers = vec![
            ("Cookie", self.cookie.as_str()),
            ("X-OpenVietGIS-CSRF", self.csrf.as_str()),
        ];
        if json {
            headers.push(("Content-Type", "application/json"));
        }
        headers
    }

    fn call(
        &self,
        method: &str,
        url: &str,
        body: Option<&J>,
    ) -> Result<http_mini::Response, String> {
        let payload = body.map(|value| dumps_with(value, COMPACT_SORTED));
        http_mini::request(
            method,
            url,
            &self.headers(body.is_some()),
            payload.as_deref().map(str::as_bytes),
            Duration::from_secs(8),
        )
    }
}

/// `check(r)`: success status required, JSON body returned.
fn check(response: http_mini::Response) -> Result<J, String> {
    if !response.is_success() {
        return Err(format!("({}, {:?})", response.status, response.text()));
    }
    parse(&response.text())
}

fn listen(actor: &Actor, url: &str, out: &mpsc::Sender<Event>) {
    let outcome = (|| -> Result<(), String> {
        let (status, body) = http_mini::open(
            "GET",
            url,
            &actor.headers(false),
            None,
            Duration::from_secs(12),
        )?;
        if status != 200 {
            return Err(status.to_string());
        }
        let mut event: Option<String> = None;
        for line in BufReader::new(body).lines() {
            let line = line.map_err(|error| error.to_string())?;
            if let Some(name) = line.strip_prefix("event: ") {
                event = Some(name.to_owned());
            }
            if let Some(data) = line.strip_prefix("data: ") {
                if out
                    .send((event.clone(), data.to_owned(), Instant::now()))
                    .is_err()
                {
                    return Ok(());
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        let _ = out.send((Some("error".to_owned()), error, Instant::now()));
    }
}

fn expect_ready(queue: &mpsc::Receiver<Event>, who: &str) -> Result<(), String> {
    match queue.recv_timeout(Duration::from_secs(6)) {
        Ok((Some(event), _, _)) if event == "ready" => Ok(()),
        Ok(other) => Err(format!(
            "{who} stream did not open with ready: {:?}",
            (other.0, other.1)
        )),
        Err(_) => Err(format!("{who} stream sent no ready event within 6s")),
    }
}

fn smoke() -> Result<String, String> {
    if std::env::var("OPENVIETGIS_ENVIRONMENT").as_deref() != Ok("test") {
        return Err("OPENVIETGIS_ENVIRONMENT must be test".to_owned());
    }
    let test_url = std::env::var("OPENVIETGIS_TEST_DATABASE_URL")
        .map_err(|_| "OPENVIETGIS_TEST_DATABASE_URL is required".to_owned())?;
    assert_safe_test_target(&test_url)?;
    if std::env::var("OPENVIETGIS_DATABASE_URL").as_deref() != Ok(test_url.as_str()) {
        return Err("OPENVIETGIS_DATABASE_URL must equal the dedicated test database".to_owned());
    }
    let required = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{name} is required"))
    };
    let origin = required("OVG_SMOKE_BASE_URL")
        .or_else(|_| required("OPENVIETGIS_E08_RUST_URL"))
        .map_err(|_| "OVG_SMOKE_BASE_URL (or OPENVIETGIS_E08_RUST_URL) is required".to_owned())?;
    let organization = required("OVG_SMOKE_ORGANIZATION_ID")?;
    let member_user = required("OVG_SMOKE_MEMBER_USER_ID")?;
    let (owner, member, outsider) = (
        Actor::from_env("OWNER")?,
        Actor::from_env("MEMBER")?,
        Actor::from_env("OUTSIDER")?,
    );
    let base = format!(
        "{}/api/v1/organizations/{organization}/chat",
        origin.trim_end_matches('/')
    );

    for actor in [&owner, &member, &outsider] {
        check(actor.call("GET", &format!("{base}/rooms"), None)?)?;
    }
    let direct = J::obj(vec![("user_id", J::s(&member_user))]);
    let room = check(owner.call("POST", &format!("{base}/rooms/direct"), Some(&direct))?)?
        .get("id")
        .and_then(J::as_str)
        .ok_or_else(|| "room response has no id".to_owned())?
        .to_owned();
    let messages = format!("{base}/rooms/{room}/messages");
    let hidden = outsider.call("GET", &messages, None)?.status;
    if hidden != 404 {
        return Err(format!(
            "nonmember read of the room returned {hidden}, expected 404"
        ));
    }

    let events = format!("{base}/events");
    let (member_tx, member_rx) = mpsc::channel();
    let (outsider_tx, outsider_rx) = mpsc::channel();
    let (member_actor, outsider_actor) = (member.clone(), outsider.clone());
    let (events_member, events_outsider) = (events.clone(), events);
    std::thread::spawn(move || listen(&member_actor, &events_member, &member_tx));
    std::thread::spawn(move || listen(&outsider_actor, &events_outsider, &outsider_tx));
    expect_ready(&member_rx, "member")?;
    expect_ready(&outsider_rx, "nonmember")?;

    let start = Instant::now();
    let message = J::obj(vec![("body", J::s("isolated realtime test"))]);
    check(owner.call("POST", &messages, Some(&message))?)?;
    let (event, data, end) = member_rx
        .recv_timeout(Duration::from_secs(6))
        .map_err(|_| "recipient received no event within 6s".to_owned())?;
    if event.as_deref() != Some("chat") || !data.contains(&room) {
        return Err(format!("unexpected recipient event ({event:?}, {data:?})"));
    }
    let listed = check(member.call("GET", &messages, None)?)?;
    let last = listed
        .get("items")
        .and_then(J::as_array)
        .and_then(|items| items.last())
        .and_then(|item| item.get("body"))
        .and_then(J::as_str);
    if last != Some("isolated realtime test") {
        return Err(format!("last message body was {last:?}"));
    }
    match outsider_rx.recv_timeout(Duration::from_secs(2)) {
        Err(RecvTimeoutError::Timeout) => {}
        Ok(unexpected) => {
            return Err(format!(
                "nonmember received an event: {:?}",
                (unexpected.0, unexpected.1)
            ))
        }
        Err(RecvTimeoutError::Disconnected) => {
            return Err("nonmember stream closed within 2s".to_owned())
        }
    }
    Ok(format!(
        "PASS real HTTP SSE: recipient received room event in {:.0} ms; nonmember received no event in 2s",
        end.duration_since(start).as_secs_f64() * 1000.0
    ))
}

pub fn run(_rest: &[String]) -> i32 {
    match smoke() {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(error) => {
            eprintln!("AssertionError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn listener_forwards_named_sse_events_and_ignores_other_lines() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut scratch = [0u8; 1024];
            let _ = stream.read(&mut scratch);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n: keepalive\n\nevent: ready\ndata: {}\n\nevent: chat\ndata: room-1\n\n",
                )
                .unwrap();
        });
        let actor = Actor {
            cookie: "ovg_session=x".to_owned(),
            csrf: "y".to_owned(),
        };
        let (tx, rx) = mpsc::channel();
        listen(&actor, &format!("http://127.0.0.1:{port}/events"), &tx);
        server.join().unwrap();
        let first = rx.recv().unwrap();
        let second = rx.recv().unwrap();
        assert_eq!(
            (first.0.as_deref(), first.1.as_str()),
            (Some("ready"), "{}")
        );
        assert_eq!(
            (second.0.as_deref(), second.1.as_str()),
            (Some("chat"), "room-1")
        );
    }

    #[test]
    fn check_rejects_failure_statuses() {
        let failure = http_mini::Response {
            status: 403,
            body: b"no".to_vec(),
        };
        assert_eq!(check(failure).unwrap_err(), "(403, \"no\")");
    }
}
