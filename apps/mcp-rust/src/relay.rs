//! Ephemeral, scope-limited paired live-map relay state. Native port of the partner-mode
//! `BridgeStore` in `apps/mcp/live_bridge.py` (no workspace tools, no GIS credentials,
//! single process, memory only). Two capabilities per pairing: the browser token (poll,
//! ping, ack, close) and the AI token (submit, result); neither can act as the other.
//! The first-party OAuth workspace store is `crate::Store`; the two are deliberately separate
//! as in the Python design. UNVERIFIED: not compiled or run in this pass.
use crate::{bridge::command_params, hash, secret, tools, CommandState, HEARTBEAT_TTL_MS, MAX_SESSIONS, SESSION_TTL_MS};
use serde_json::{json, Value};
use std::collections::HashMap;
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub const COMMAND_TTL_MS: u64 = 40_000;
/// `(http status, message)`; the transport maps it to its JSON error body.
pub type Fail = (u16, String);
fn fail<T>(status: u16, message: &str) -> Result<T, Fail> { Err((status, message.into())) }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role { Browser, Ai }
struct Command { id: String, method: String, params: Value, expires: u64, state: CommandState, result: Option<Value> }
struct Session { browser: [u8; 32], ai: [u8; 32], expires: u64, seen: u64, command: Option<Command>, last_command: Option<u64> }

#[derive(Default)]
pub struct Relay { sessions: HashMap<String, Session> }
impl Relay {
    fn purge(&mut self, now: u64) {
        self.sessions.retain(|_, s| now < s.expires && now.saturating_sub(s.seen) <= HEARTBEAT_TTL_MS);
    }
    fn get(&mut self, sid: &str, token: &str, role: Role, now: u64) -> Result<&mut Session, Fail> {
        self.purge(now);
        let s = self.sessions.get_mut(sid).ok_or((404, "Session unavailable".to_string()))?;
        let want = if role == Role::Browser { &s.browser } else { &s.ai };
        if !bool::from(want.ct_eq(&hash(token))) { return fail(404, "Session unavailable"); }
        Ok(s)
    }
    fn expire(s: &mut Session, now: u64) {
        if let Some(c) = s.command.as_mut() { if c.state.pending() && now >= c.expires { c.state = CommandState::Expired; } }
    }
    pub fn create(&mut self, now: u64) -> Result<Value, Fail> {
        self.purge(now);
        if self.sessions.len() >= MAX_SESSIONS { return fail(429, "Bridge is busy"); }
        let (sid, browser, ai) = (Uuid::new_v4().to_string(), secret(), secret());
        self.sessions.insert(sid.clone(), Session { browser: hash(&browser), ai: hash(&ai), expires: now.saturating_add(SESSION_TTL_MS), seen: now, command: None, last_command: None });
        Ok(json!({"session_id":sid,"browser_token":browser,"ai_token":ai,"expires_in":SESSION_TTL_MS/1000}))
    }
    pub fn ping(&mut self, sid: &str, token: &str, now: u64) -> Result<Value, Fail> {
        let s = self.get(sid, token, Role::Browser, now)?;
        s.seen = now; Self::expire(s, now);
        Ok(json!({"alive":true}))
    }
    pub fn poll(&mut self, sid: &str, token: &str, now: u64) -> Result<Value, Fail> {
        let s = self.get(sid, token, Role::Browser, now)?;
        s.seen = now; Self::expire(s, now);
        Ok(match s.command.as_mut().filter(|c| c.state == CommandState::Queued) {
            Some(c) => { c.state = CommandState::Claimed; json!({"command":{"id":c.id,"method":c.method,"params":c.params,"expires_in":c.expires.saturating_sub(now) as f64/1000.0}}) }
            None => json!({"command":null}),
        })
    }
    pub fn submit(&mut self, sid: &str, token: &str, method: &str, params: &Value, now: u64) -> Result<Value, Fail> {
        let s = self.get(sid, token, Role::Ai, now)?;
        Self::expire(s, now);
        let params = command_params(method, params).map_err(|e| (422, e.0))?;
        if s.command.as_ref().is_some_and(|c| c.state != CommandState::Expired) { return fail(409, "Previous command still pending or unread"); }
        if s.last_command.is_some_and(|t| now.saturating_sub(t) < 2_000) { return fail(429, "Try again after two seconds"); }
        s.last_command = Some(now);
        let id: String = Uuid::new_v4().simple().to_string().chars().take(24).collect();
        s.command = Some(Command { id: id.clone(), method: method.into(), params, expires: s.expires.min(now.saturating_add(COMMAND_TTL_MS)), state: CommandState::Queued, result: None });
        Ok(json!({"command_id":id}))
    }
    /// `ok` is the browser's explicit decision; the result is cleaned by the same native validator as the OAuth store.
    pub fn ack(&mut self, sid: &str, token: &str, cid: &str, ok: Option<bool>, result: &Value, now: u64) -> Result<Value, Fail> {
        let s = self.get(sid, token, Role::Browser, now)?;
        s.seen = now; Self::expire(s, now);
        let c = s.command.as_mut().filter(|c| c.id == cid && c.state == CommandState::Claimed).ok_or((409, "Command unavailable".to_string()))?;
        let ok = ok.ok_or((422, "Invalid acknowledgement".to_string()))?;
        c.result = if ok { Some(tools::clean_result(&c.method, result).map_err(|_| (422, "Invalid result".to_string()))?) } else { None };
        c.state = if ok { CommandState::Done } else { CommandState::Denied };
        Ok(json!({"accepted":true}))
    }
    /// Terminal states are returned once and then forgotten, exactly like the Python relay.
    pub fn result(&mut self, sid: &str, token: &str, cid: &str, now: u64) -> Result<Value, Fail> {
        let s = self.get(sid, token, Role::Ai, now)?;
        Self::expire(s, now);
        let c = s.command.as_ref().filter(|c| c.id == cid).ok_or((404, "Command unavailable".to_string()))?;
        let state = serde_json::to_value(c.state).unwrap_or(Value::Null);
        if c.state.terminal() {
            let out = json!({"state":state,"result":c.result});
            s.command = None;
            Ok(out)
        } else {
            Ok(json!({"state":state}))
        }
    }
    pub fn close(&mut self, sid: &str, token: &str, now: u64) -> Result<Value, Fail> {
        self.get(sid, token, Role::Browser, now)?;
        self.sessions.remove(sid);
        Ok(json!({"closed":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(r: &mut Relay) -> (String, String, String) {
        let c = r.create(0).unwrap();
        (c["session_id"].as_str().unwrap().into(), c["browser_token"].as_str().unwrap().into(), c["ai_token"].as_str().unwrap().into())
    }
    #[test]
    fn full_round_trip_with_role_separation_and_single_consumption() {
        let mut r = Relay::default();
        let (sid, browser, ai) = pair(&mut r);
        assert_eq!(r.submit(&sid, &browser, "map_view", &json!({}), 1).unwrap_err().0, 404, "browser token cannot submit");
        assert_eq!(r.poll(&sid, &ai, 1).unwrap_err().0, 404, "ai token cannot poll");
        let cid = r.submit(&sid, &ai, "map_view", &json!({}), 1).unwrap()["command_id"].as_str().unwrap().to_string();
        assert!(cid.len() >= 20);
        assert_eq!(r.result(&sid, &ai, &cid, 2).unwrap()["state"], "queued");
        let polled = r.poll(&sid, &browser, 2).unwrap();
        assert_eq!(polled["command"]["id"], cid.as_str());
        assert_eq!(r.ack(&sid, &browser, &cid, Some(true), &json!({"crs":"EPSG:3857"}), 3).unwrap_err().0, 422, "result must be WGS84");
        let view = json!({"crs":"EPSG:4326","center":[1,2],"bbox":[0,0,3,3],"zoom":6,"extra":"dropped"});
        r.ack(&sid, &browser, &cid, Some(true), &view, 3).unwrap();
        let done = r.result(&sid, &ai, &cid, 4).unwrap();
        assert_eq!(done["state"], "done");
        assert!(done["result"].get("extra").is_none());
        assert_eq!(r.result(&sid, &ai, &cid, 5).unwrap_err().0, 404, "terminal result is consumed once");
    }
    #[test]
    fn pacing_pending_validation_denial_and_expiry() {
        let mut r = Relay::default();
        let (sid, browser, ai) = pair(&mut r);
        assert_eq!(r.submit(&sid, &ai, "gis_changeset", &json!({}), 1).unwrap_err().0, 422);
        assert_eq!(r.submit(&sid, &ai, "map_navigate", &json!({"longitude":999,"latitude":0,"zoom":1}), 1).unwrap_err().0, 422);
        let cid = r.submit(&sid, &ai, "map_view", &json!({}), 1).unwrap()["command_id"].as_str().unwrap().to_string();
        assert_eq!(r.submit(&sid, &ai, "map_view", &json!({}), 2).unwrap_err().0, 409, "previous command pending");
        r.poll(&sid, &browser, 2).unwrap();
        r.ack(&sid, &browser, &cid, Some(false), &Value::Null, 3).unwrap();
        assert_eq!(r.result(&sid, &ai, &cid, 3).unwrap()["state"], "denied");
        assert_eq!(r.submit(&sid, &ai, "map_view", &json!({}), 1_500).unwrap_err().0, 429, "two second pacing");
        let cid = r.submit(&sid, &ai, "map_view", &json!({}), 2_001).unwrap()["command_id"].as_str().unwrap().to_string();
        for beat in [12_000, 24_000, 36_000, 41_000] { r.ping(&sid, &browser, beat).unwrap(); } // keep the pairing alive
        assert_eq!(r.result(&sid, &ai, &cid, 2_001 + COMMAND_TTL_MS).unwrap()["state"], "expired");
        assert_eq!(r.ack(&sid, &browser, &cid, Some(true), &Value::Null, 2_001 + COMMAND_TTL_MS).unwrap_err().0, 409);
    }
    #[test]
    fn heartbeat_expiry_close_and_capacity() {
        let mut r = Relay::default();
        let (sid, browser, ai) = pair(&mut r);
        assert_eq!(r.ping(&sid, &browser, HEARTBEAT_TTL_MS + 1).unwrap_err().0, 404, "no heartbeat, no session");
        assert_eq!(r.submit(&sid, &ai, "map_view", &json!({}), HEARTBEAT_TTL_MS + 1).unwrap_err().0, 404);
        let (sid, browser, _) = pair(&mut r);
        r.close(&sid, &browser, 1).unwrap();
        assert_eq!(r.ping(&sid, &browser, 2).unwrap_err().0, 404);
        for _ in 0..MAX_SESSIONS { let _ = r.create(10); }
        assert_eq!(r.create(10).unwrap_err().0, 429);
    }
}
