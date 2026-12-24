# tally

Claude and Antigravity usage limits in one line, in your prompt or when a shell opens.

```
claude 56% · 67%   org 91% (4:50pm) · 29% (3h)   agy 0% · 30%
```

For each account: how much of the 5-hour limit is used, then of the weekly limit.

- From 80% the number is yellow and its reset time follows; from 95% it is red.
- `–` means the window has reset since the last reading, or was never seen.
- A trailing `(3h)` is the age of the reading, shown once it is over an hour old. An idle session
  that repeats the same number makes it look new again.

## How it works

Claude Code sends your limits to its [status line](https://code.claude.com/docs/en/statusline)
command. `tally record` saves them, one small file per account in `~/.local/state/tally`, and
prints nothing, so no status line appears. `tally` prints what was saved. There is no network
access, no login is read and nothing runs in the background.

So the numbers are as new as your last Claude Code activity on this computer. Use on claude.ai
or another machine shows up the next time Claude Code runs here.

Within one window the highest reading is kept, because an idle session can repeat an old one. If
Anthropic lowers your usage without moving the reset time, delete the account's file to start over.

## Install

Needs Rust 1.89 or later and a Claude subscription.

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

Accounts are named after their directory: `~/.claude` is `claude`, `~/.claude-org` is `org`. Two
directories with the same last name would share one entry. `agy` is taken by the Antigravity CLI.

To undo it, remove those lines, `~/.local/bin/tally` and `~/.local/state/tally`.

## Licence

MIT
