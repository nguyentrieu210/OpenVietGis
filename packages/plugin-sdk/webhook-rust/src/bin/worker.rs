//! Replaces `python3 packages/plugin-sdk/native_webhook_worker.py` (UNVERIFIED).

fn main() -> std::process::ExitCode {
    ovg_webhook::runner::run_native()
}
