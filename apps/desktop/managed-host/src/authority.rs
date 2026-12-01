//! Process-local authorization generation, shared by a native session, its
//! transports and signed packages. This is not an OS-persisted revocation record.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
#[derive(Clone, Default)]
pub(crate) struct Authority(Arc<AtomicBool>);
impl Authority {
    pub(crate) fn active(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
    pub(crate) fn invalidate(&self) {
        self.0.store(true, Ordering::Release);
    }
}
