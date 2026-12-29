## Delegation Rules

- Keep architecture, tricky debugging, and final verification on Opus.
- Use Claude Code's built-in subagents (`model: haiku` for file/log lookups, `model: sonnet` for quick read-only checks) whenever no edits are needed.
- For isolated feature edits or test writing, call `delegate_task` with provider `opencode` in a separate git worktree using `auto/coding:free` (fallback: `freeai/auto/coding:free`).
- For fast mechanical edits and boilerplate, use `opencode` with `auto/coding:fast` (fallback: `apinex/free/deepseek-v4.1-flash`).
- When a delegated coding task needs a stronger pinned free model, use `apinex/free/claude-sonnet-4.6` or `apinex/free/qwen-3.8-max` on `opencode`. Never pick `aihorde/*`, `horde/*`, or `:batch` models.
- For second-opinion diff reviews and focused bug fixes, call `delegate_task` with provider `antigravity` using `gemini-helium` (fallback: `gemini-4-hydrogen` if quota is hit or summarizing pasted text without search).
- Always pass exact file paths, line ranges, and a test command to run before finishing.
