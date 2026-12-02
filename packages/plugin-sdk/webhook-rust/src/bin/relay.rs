//! Replaces `python3 packages/plugin-sdk/webhook_relay.py` (UNVERIFIED).

fn main() -> std::process::ExitCode {
    ovg_webhook::runner::run_relay()
}
