//! Native authorization generation. A durable host can attach an OS-owned
//! revocation record; every clone observes it and invalidation is fail-closed.
use crate::R;
use std::{
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
pub(crate) trait DurableAuthority {
    fn active(&self) -> bool;
    fn invalidate(&self) -> R<()>;
}
#[derive(Clone, Default)]
pub(crate) struct Authority {
    revoked: Arc<AtomicBool>,
    durable: Option<Rc<dyn DurableAuthority>>,
}
impl Authority {
    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn durable(guard: Rc<dyn DurableAuthority>) -> Self {
        Self {
            revoked: Arc::default(),
            durable: Some(guard),
        }
    }
    pub(crate) fn is_durable(&self) -> bool {
        self.durable.is_some()
    }
    pub(crate) fn active(&self) -> bool {
        if self.revoked.load(Ordering::Acquire) {
            return false;
        }
        if self.durable.as_ref().is_some_and(|v| !v.active()) {
            self.invalidate();
            return false;
        }
        true
    }
    pub(crate) fn invalidate_checked(&self) -> R<()> {
        self.revoked.store(true, Ordering::Release);
        match &self.durable {
            Some(guard) => guard.invalidate(),
            None => Ok(()),
        }
    }
    pub(crate) fn invalidate(&self) {
        let _ = self.invalidate_checked();
    }
}
