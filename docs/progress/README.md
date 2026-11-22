# Progress log

One file per day that had work: `YYYY-MM-DD.md`. The rules for when to write it are in `AGENTS.md` (Progress log).

- The date is the day the session **started**: a session that runs past midnight stays in the same file.
- One `## <branch>` section per session. If the file already exists, add a section, or complete the section of the same branch.
- No commit hashes: the log is written before the closing commit, and squash merges replace branch hashes anyway.
- Item status lives in `ROADMAP.md`. Next steps here point to roadmap item IDs and don't repeat their status.
- Follow the privacy rules in `AGENTS.md`: no names, no serial numbers, no keystrokes, no verbatim quotes.

## Template

```markdown
# YYYY-MM-DD

## <branch>

**Roadmap items:** <IDs, e.g. T0, M1>

### Commits
- <subject>
- <subject> (this commit)

### Done
- <what changed, and why when it isn't obvious>

### Verified
- <what was checked, how: tests, author checklist on hardware, review>

### Not verified
- <what is still unchecked, and what would check it>

### Next steps
1. <most important first, with the roadmap item ID>
```
