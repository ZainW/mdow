---
name: update-web-changelog
description: Update the website changelog and RSS feed when releasing a new version. Use after bumping the app version and before pushing a release tag.
---

This is one step of a full release. For bumping the version, tagging, and GitHub/CI, use the `release` skill.

1. Add the new version's section to `apps/web/content/changelog.md` with concise `- ` bullets, not paragraphs.
2. Run `pnpm run --filter web generate:static`.
3. Run `pnpm run --filter web test`.
