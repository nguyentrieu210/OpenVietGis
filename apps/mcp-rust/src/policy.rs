//! GIS workflow instructions sent in MCP `initialize`. Verbatim text of the retired Python adapter
//! (`apps/mcp/gis_engineering_policy.py`, archived ref backup/085-before-python-retirement-20261202).
//! UNVERIFIED: not compiled or run in this pass.

pub const GIS_INSTRUCTIONS: &str = "OpenVietGIS autonomous GIS workflow. Complete the user's authorized GIS task end-to-end without asking whether to continue after routine steps.\nStart with connected workspace/project and current layer metadata, capabilities, revision pins, CRS and selection. Use existing context; do not guess project, units, CRS or feature IDs.\nRead/query, preview geometry or topology, validate proposed changes, then perform only explicitly authorized changes using the current revision pins, stable operation IDs and required GIS/client approval. Never bypass project permissions or approval requirements. Ask only for unresolved material ambiguity or risky scope expansion.\nFor async operation tickets poll status with bounded retries, do not resubmit an uncertain write; check actual outcome before retrying. On stale revision refresh metadata and recompute; on access denied stop the affected operation. On disconnected workspace provide one actionable reconnect instruction. Verify resulting layer/feature counts and validity, preserve unrelated data and report actual results or blockers. For read-only workflows, never mutate data.";

/// Appended after the shared policy only for the first-party HTTP server, which also serves prompts.
pub const PROMPT_HINT: &str = "\nDiscover built-in GIS workflows using prompts/list and prompts/get. Select an explicit workspace when several are connected. All persistent writes require browser approval; never retry a pending operation.";

#[cfg(test)]
mod tests {
    use super::*;
    /// The retired Python source is the oracle; its text is pinned by length and by the contract phrases
    /// clients rely on (read-only never mutates, bounded polling, no resubmit of uncertain writes).
    #[test]
    fn keeps_the_pinned_policy_text() {
        assert!(GIS_INSTRUCTIONS.starts_with("OpenVietGIS autonomous GIS workflow."));
        for phrase in ["do not guess project, units, CRS or feature IDs", "poll status with bounded retries, do not resubmit an uncertain write", "on access denied stop the affected operation", "For read-only workflows, never mutate data."] {
            assert!(GIS_INSTRUCTIONS.contains(phrase), "{phrase}");
        }
        assert_eq!(GIS_INSTRUCTIONS.len(), 1125);
    }
}
