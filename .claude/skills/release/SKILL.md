---
name: release
description: Cut a full Mdow release. Bumps the app version, updates the website changelog and RSS feed, commits on main, tags vX.Y.Z, and follows GitHub Release CI plus the Cloudflare site deploy. Use when the user asks to release, ship, cut a version, bump the version, or publish.
---

# Release

Do this on a clean `main` that matches `origin/main`. Do not skip changelog/RSS. v1.6.1 shipped without them and needed a follow-up commit.

## 1. Version

Bump `version` in the root `package.json` and the same `version` in `apps/rune/Cargo.toml`. Leave `apps/web/package.json` alone.

Patch for fixes and small additions. Minor for user-facing features. Match recent history (`1.5.1` command palette, `1.4.1` native beta).

## 2. Changelog and static site files

Add the new version's section to `apps/web/content/changelog.md` with concise `- ` bullets, not paragraphs. Then regenerate the static files:

```bash
pnpm run --filter web generate:static
```

Commit the updated `apps/web/public/changelog/rss.xml` (and any synced `apps/web/public/docs/*.md`).

## 3. Verify

Run the `verify` skill.

## 4. Commit, push, tag

Commit on `main` (this is how prior releases were cut):

```text
chore: bump to vX.Y.Z
```

Push `main`, then create a lightweight tag on that commit and push it. The tag name must be `v` plus the root version (`v1.6.2`).

```bash
git tag vX.Y.Z
git push origin vX.Y.Z
```

Do not force-push. Do not skip hooks.

## 5. GitHub Release notes

Pushing the tag starts `.github/workflows/release.yml`. It creates a draft named after the tag and uploads the signed and notarized `Mdow-X.Y.Z.zip` for Mac, the `Mdow-X.Y.Z-x86_64.AppImage` built by `linux.yml`, and `Mdow-X.Y.Z-linux-SHA256SUMS`. Once all assets are attached, the workflow publishes the release with `--latest`.

As soon as the draft exists, set notes from the changelog bullets (no `Latest release.` line):

```bash
gh release edit vX.Y.Z --title vX.Y.Z --notes "$(cat <<'EOF'
- bullet
EOF
)"
```

If the draft is not there yet, wait and retry. Do not `gh release create` a published release before CI finishes; the workflow publishes the draft only once the Mac and Linux apps are on it.

## 6. Website

Cloudflare Workers Builds deploys `mdow` from `main` automatically. Do not `wrangler deploy` unless that build fails.

Confirm a new build for the bump commit succeeds, then check:

- https://mdow.wania.app/changelog
- https://mdow.wania.app/changelog/rss.xml

The download page reads GitHub `releases/latest`, so it stays on the previous version until CI publishes.

## 7. Wait until it is actually out

Poll `gh run list --workflow=release.yml --branch vX.Y.Z` until the run succeeds. Then confirm:

```bash
gh release view vX.Y.Z
```

The release must be published (not draft), marked latest, and include `Mdow-X.Y.Z.zip` and `Mdow-X.Y.Z-x86_64.AppImage`.

## 8. If something is already tagged

Never retag. Fix forward with a new patch version.
