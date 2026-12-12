//! QGIS snapshot decisions. The binding retains feature values and stable IDs.
//! Only equality and presence flags cross the ABI, never coordinates or credentials.

const MAX_FEATURES: usize = 3_000_000; // union of three million-feature snapshots
const INVALID: i32 = -1;
const DELETE_DENIED: i32 = -2;
const TOO_MANY: i32 = -3;

fn resolve(rows: &mut [u8], mode: u8, limit: usize) -> i32 {
    match mode {
        // Three-way recovery. Missing and null are distinct at the caller.
        0 => {
            for row in rows {
                *row = match *row {
                    1 | 2 | 7 => 1, // local == remote or remote unchanged
                    4 => 2,         // local unchanged
                    0 => 3,         // concurrent edits, including delete vs edit
                    _ => return INVALID,
                };
            }
        }
        // Snapshot delta. A rejected batch never reaches the write path.
        1 | 2 => {
            if mode == 1 && rows.contains(&1) {
                return DELETE_DENIED;
            }
            let mut count = 0;
            for row in rows {
                *row = match *row {
                    1 => 1, // baseline only: delete
                    2 => 2, // current only: create
                    3 => 3, // both present but unequal: update
                    7 => 0, // unchanged
                    _ => return INVALID,
                };
                count += usize::from(*row != 0);
                if count > limit {
                    return TOO_MANY;
                }
            }
        }
        _ => return INVALID,
    }
    0
}

/// Replace one byte of input flags per feature with the corresponding decision.
/// # Safety
/// The caller must exclusively own a writable buffer of exactly len bytes
/// for the duration of this call. The pointer is never retained.
#[no_mangle]
pub unsafe extern "C" fn ovg_snapshot_v1(data: *mut u8, len: usize, mode: u8, limit: usize) -> i32 {
    if len > MAX_FEATURES || data.is_null() {
        return INVALID;
    }
    // SAFETY: caller guarantees exclusive access. Length is bounded above.
    let rows = unsafe { std::slice::from_raw_parts_mut(data, len) };
    resolve(rows, mode, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_way_merge_rejects_inconsistent_equality() {
        let mut rows = [0, 1, 2, 4, 7];
        assert_eq!(resolve(&mut rows, 0, 0), 0);
        assert_eq!(rows, [3, 1, 1, 2, 1]);
        assert_eq!(resolve(&mut [5], 0, 0), INVALID);
    }

    #[test]
    fn deny_deletes_and_bound_the_complete_delta() {
        let mut rows = [1, 2, 3, 7];
        assert_eq!(resolve(&mut rows, 1, 3), DELETE_DENIED);
        assert_eq!(resolve(&mut rows, 2, 3), 0);
        assert_eq!(rows, [1, 2, 3, 0]);
        assert_eq!(resolve(&mut [3; 1001], 1, 1000), TOO_MANY);
        assert_eq!(resolve(&mut [7; 1001], 1, 1000), 0);
    }
}
