//! Conservative native process-clock anchor. Reopening a process requires fresh
//! trusted server time/lease validation; no persisted or renderer-provided time.
use crate::{Error, HostClock};
use ovg_managed_mobile::lease::Clock;
use std::{
    cell::Cell,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
pub struct ProcessClock {
    started: Instant,
    id: String,
    last_wall: Cell<i64>,
    initial_wall: i64,
}
impl ProcessClock {
    pub fn new() -> Result<Self, Error> {
        let initial_wall = wall()?;
        Ok(Self {
            started: Instant::now(),
            id: Uuid::new_v4().to_string(),
            last_wall: Cell::new(initial_wall),
            initial_wall,
        })
    }
}
pub(crate) fn wall() -> Result<i64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .ok_or(Error::Locked)
}
impl HostClock for ProcessClock {
    fn now(&self) -> Result<Clock, Error> {
        let w = wall()?;
        if w < self.last_wall.get() {
            return Err(Error::Locked);
        }
        self.last_wall.set(w);
        Ok(Clock {
            boot_id: self.id.clone(),
            monotonic_ms: u64::try_from(self.started.elapsed().as_millis())
                .map_err(|_| Error::Locked)?
                .max(
                    u64::try_from(w.checked_sub(self.initial_wall).ok_or(Error::Locked)?)
                        .map_err(|_| Error::Locked)?,
                ),
            wall_ms: w,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_process_anchor_and_monotonic() {
        let a = ProcessClock::new().unwrap();
        let b = ProcessClock::new().unwrap();
        let x = a.now().unwrap();
        let y = a.now().unwrap();
        assert_eq!(x.boot_id, y.boot_id);
        assert!(y.monotonic_ms >= x.monotonic_ms);
        assert_ne!(x.boot_id, b.now().unwrap().boot_id);
        a.last_wall.set(i64::MAX);
        assert_eq!(a.now().err(), Some(Error::Locked));
    }
}
