# OpenVietGIS Agent Kit — November 2026 dispatch records

For current engineering tasks, start with [AGENTS.md](../../AGENTS.md) and the [coding-agent guide](../coding-agents/README.md). The dispatch examples below record the November 2026 control-kit and MicroStation workstreams. The [`ovg-ops` dispatcher](../../tools/ovg-ops/src/agent_kit.rs) implements both commands. The VPS paths, branches and CLI availability below describe the original environment.

This kit does not include an AI model or credentials. It prepares five isolated Git
worktrees and task contracts for authenticated Codex/Claude CLI agents, with a
single-run lock to protect a low-memory server. Spec Kit remains the governing
specification workflow; this kit is its worktree/ownership dispatch layer.

## Workstreams

| ID | Track | Task contract | Own output |
| --- | --- | --- | --- |
| 01 | Git | [Task contract](01-git-governance.md) | [Evidence](../qa/agent-01-git.md) |
| 02 | Frontend | [Task contract](02-frontend-parity.md) | [Evidence](../qa/agent-02-frontend.md) |
| 03 | Backend | [Task contract](03-api-plugin-migrations.md) | [Evidence](../qa/agent-03-backend.md) |
| 04 | Release | [Task contract](04-release-rollback.md) | [Evidence](../qa/agent-04-release.md) |
| 05 | QA | [Task contract](05-qa-acceptance.md) | [Evidence](../qa/agent-05-qa.md) |

## Initialize on VPS (safe to repeat)

~~~bash
cd /opt/openvietgis-control-kit-20261123
cargo run --locked -q -p ovg-ops -- agent-kit prepare \
  --repo /opt/openvietgis-control-kit-20261123 \
  --base maintenance/control-kit-20261123 \
  --root /opt/openvietgis-agent-worktrees
cargo run --locked -q -p ovg-ops -- agent-kit status --root /opt/openvietgis-agent-worktrees
~~~

Each lane is a real Git worktree plus a distinct agentkit/<track>-20261123
branch. They all start from the same committed base SHA, not current dirty code.

## Execute after CLI authorization/quota is available

At the recorded checkpoint, the VPS had neither `codex` nor `claude` in `PATH`,
so execution there was expected to refuse. Preparation, status and tests could
still run.
Do not copy a browser OAuth token, API key or CLI session from Windows to VPS.
Instead run the same kit against a clean local clone on an authenticated host,
or install/authenticate an agent CLI securely on the target host.

Dry-run (no AI invoked):

~~~bash
cargo run --locked -q -p ovg-ops -- agent-kit run --track frontend --engine codex
~~~

Explicit real execution (one agent at a time):

~~~bash
cargo run --locked -q -p ovg-ops -- agent-kit run --track frontend --engine codex --execute
~~~

Claude engine is optional via --engine claude. If model usage quota is exhausted
the engine exits with a failure; the kit does not retry or bypass account limits.
Logs and lock are stored outside Git under the agent root. Review logs for
privacy before sharing. On machines with limited free memory, keep concurrency 1.

## Review and merge gate

1. Agent edits only its own worktree. Re-run status to inspect dirty paths
   and commits. A READY state means no changes, not task completion.
2. Review output and diff on the relevant agentkit/* branch, and run
   lightweight checks. Production tests must use a safe test environment.
3. Open an individual PR for each completed, independently validated lane.
4. Do not auto-merge, push or deploy from this kit. Run CI, security review and
   acceptance before a human approves merge. Production releases remain pinned
   to immutable tested SHA with rollback evidence.

## Safety constraints

- No deletion, force-push, resets, database operations or service changes.
- No writable shared worktree across agents.
- No unverified assumption that a public route or code-level feature works.
- No secrets or long-lived cloud credentials in prompts/logs/repo.
- No future claim that five agents are running merely because five worktrees exist.

---

## R025 MicroStation V8i Bridge Agent Track

The governing [historical SPEC 025](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/025-microstation-v8i-bridge/spec.md) is pinned in the archive. The original dispatch branch was `feature/025-microstation-v8i-bridge`.

Five isolated tracks: windows, backend, frontend, qa, release. Each track owns a separate Git worktree and task contract. The installed dispatcher **prepares** agent runs but cannot execute an AI model without an authenticated `codex` or `claude` CLI.

Prepare:
```sh
cargo run --locked -q -p ovg-ops -- agent-kit-v8i prepare --repo /opt/openvietgis-v8i-bridge --base feature/025-microstation-v8i-bridge --root /opt/openvietgis-v8i-agent-worktrees --suffix v8i-20261123
cargo run --locked -q -p ovg-ops -- agent-kit-v8i status --root /opt/openvietgis-v8i-agent-worktrees
```

Once an authorized agent CLI is actually installed on the execution host, run one track at a time using `--execute`. Without `--execute`, only a **dry-run** is printed. Do not copy OAuth tokens from user devices to VPS, do not alter existing live services, and do not claim the agents are actively running based on prepared worktrees.

Each agent must submit a scoped diff, verification evidence, and unresolved blockers for review. No automatic merge or deploy.
