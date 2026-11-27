# input-configurator

Remap keyboard, mouse and game-controller buttons on Linux, with ease of use as the top priority: see your device, click the button, choose what it does.

**Status:** work in progress, no code yet. The specification is done; the UX mockup (v3) gets an update to v4 before GUI work starts (ROADMAP M4, step 0). The roadmap is in `ROADMAP.md`.

MIT licence.

## Contributing

Start with `AGENTS.md`: it's the entry point for agents and humans alike, with the reading order, the safety rules for real input devices, and how work is recorded.

### Optional: privacy failsafe

Tracked files must not contain personal details (`AGENTS.md`, Privacy). A pre-commit hook can block a commit that adds a term you list, or that uses a listed email as author. It's optional and local to your clone.

```sh
git config core.hooksPath .githooks
git config user.email <your GitHub noreply address>   # keeps your personal address out of commits
# One term per line (names, personal email addresses…); '#' starts a comment.
# This file is inside .git, so it is never committed, and it's shared by all your worktrees.
$EDITOR "$(git rev-parse --git-common-dir)/info/privacy-denylist"
```

To bypass it once, on purpose: `git commit --no-verify`.
