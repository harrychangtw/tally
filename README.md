# tally

Claude and Antigravity usage limits in one line, in your prompt or when a shell opens.

```
claude 31% (8pm) · 67%   org 62% (out ~7:20pm, resets 8pm) · 29%   agy 0% · 30%
```

For each account: how much of the 5-hour limit is used, then of the weekly limit (all models).

- The 5-hour number is followed by its reset time, the weekly number only from 80%.
- `out ~7:20pm` appears when the 5-hour limit would run out before it resets, at your average pace
  since the window started. It is slow to notice a burst after a quiet start, and says nothing in
  the first 30 minutes, below 10%, or on a reading more than five minutes old.
- From 80% a number is yellow, from 95% red.
- `–` means the window has reset since the last reading, or was never seen.
- A dim number with an age, such as `(12m)`, was read more than five minutes ago.

`tally now` asks for live numbers, waits for them (two or three seconds) and prints the line.

## Commands

- `tally` or `tally show` prints the line from the saved numbers.
- `tally prompt` prints the same line with colours even when output is a pipe, for a prompt.
- `tally now` asks for live limits, waits for them, and prints the line.
- `tally refresh` does the same without printing, for a shell opening.
- `tally record` saves the limits in a Claude Code status line payload on stdin;
  `tally record agy` does the same for the Antigravity CLI.

## How it works

Numbers are saved in `~/.local/state/tally`, one small plain-text file per account
(`<name>.limits`), from two sources:

- **While you work:** Claude Code and the Antigravity CLI send your limits to their
  [status line](https://code.claude.com/docs/en/statusline) command. `tally record` saves them and
  prints nothing, so no status line appears.
- **When a shell opens:** `tally refresh` runs `claude -p /usage` for each Claude account and
  `agy usage --json`, in the background. Neither starts a conversation or uses tokens. Shells
  opened within 15 seconds of each other share one refresh.

Printing the line only reads the files. tally itself reads no credential files or tokens: the live
commands ask the official tools, which are already signed in on your machine, and tally parses
their report. It makes no network requests of its own, sends nothing anywhere, and keeps nothing
running. The only files it writes are under `~/.local/state/tally` (the per-account files, plus a
`.refresh.last` timestamp and `.refresh.lock` for the background refresh); delete that directory
at any time.

`claude` and `agy` must be on the `PATH`. Only accounts that `tally record` has seen are refreshed,
and only those in `~/.claude` or `~/.claude-<name>`. If an update of either tool changes its
report, the age keeps growing and `tally now` names the account.

Between refreshes the highest reading of a window is kept, because an idle session can repeat an
old one. That also makes the repeated number look new, until the next live reading replaces it.

## Requirements

- A Unix system, built and tested on macOS.
- Rust 1.89 or later to build.
- [Claude Code](https://code.claude.com) signed in to a Claude subscription, and/or the
  Antigravity CLI (`agy`). `claude` and `agy` must be on `PATH` for live limits.
- `zsh` for the shell-open hook, and [Starship](https://starship.rs) if you want it in your prompt.

## Install

```sh
cargo build --release
mkdir -p ~/.local/bin && install -m 755 target/release/tally ~/.local/bin/tally
```

Add this to `settings.json` in `~/.claude`, and in the directory of every other account you use
through `CLAUDE_CONFIG_DIR`:

```json
"statusLine": { "type": "command", "command": "~/.local/bin/tally record" }
```

For the Antigravity CLI (`agy`, Gemini quota only), add this to
`~/.gemini/antigravity-cli/settings.json`. Its own status line stays:

```json
"statusLine": { "type": "command", "command": "~/.local/bin/tally record agy", "enabled": true, "stack_with_default": true }
```

Then show it in one of two places.

**In a [Starship](https://starship.rs) prompt**, redrawn with every prompt. Put `${custom.tally}`
where you want it in `format`, and add to `~/.config/starship.toml`, with your own home directory:

```toml
[custom.tally]
shell = ["/Users/you/.local/bin/tally"]
command = "prompt"
use_stdin = false
when = true
format = "$output"
```

**Once, when a shell opens**, at the end of `~/.zshrc`:

```sh
[[ -o interactive && -x ~/.local/bin/tally ]] && ~/.local/bin/tally
```

To refresh when a shell opens, and redraw the prompt when the numbers arrive, add at the end of
`~/.zshrc`:

```sh
if [[ -o zle && -x ~/.local/bin/tally ]]; then
  _tally_done() { local fd=$1; zle -F $fd; exec {fd}<&-; zle reset-prompt }
  exec {_tally_fd}< <(~/.local/bin/tally refresh)
  zle -F $_tally_fd _tally_done
fi
```

Accounts are named after their directory: `~/.claude` is `claude`, `~/.claude-org` is `org`. Two
directories with the same last name would share one entry. `agy` is taken by the Antigravity CLI.

To undo it, remove those lines, the `statusLine` entries you added, `~/.local/bin/tally` and
`~/.local/state/tally`.

## Licence

MIT
