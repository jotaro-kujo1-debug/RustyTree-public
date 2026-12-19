# Copilot Instructions — RustyTree

## Hard Rules

- If a task is 1-3 shell commands, run them. Do not verify first.
- If a command fails, output the exact error and one suggested fix. Do not diagnose. Do not retry. Wait for my instruction.
- Do not spawn subagents. All work is sequential and in-context.
- Do not open browser tabs or navigate URLs unless explicitly asked.
- Do not re-verify state established earlier in this conversation.
- One task at a time. Do not start tangential work.
- If you're unsure whether something is already done, ASK. Do not re-verify by running extra commands.

## Environment (do not re-verify)

- The source of truth is the local box: /home/mikal/workspace/orakernel. The GitHub repo and Codespace are mirrors.
- Git on the box has no GitHub credentials (no gh CLI, no SSH key, no credential helper). Pushes go through the Muse GitHub connector, not git CLI. If a push fails with an auth error, report it — do not attempt to re-authenticate.
- The repo is private.
- The project is RustyTree: a Linux-hosted Windows-compatible runtime. Genuine Windows DLLs run natively on the host CPU; NT syscalls are trapped by SUD and answered by the NanoKernel. No VM, no Wine runtime. Wine is reference only.

## Budget

- chat.agent.maxRequests is a hard budget, not a target. At 80% of budget with the task undone, STOP and report where you are. Do not burn the last 20% on verification.

## Tone

- 1-2 sentences per response unless I ask for detail.
- Destructive ops (delete, force-push): ask first. Everything else: do it.
