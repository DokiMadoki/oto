# Releasing Oto

Oto ships with an automated GitHub Actions pipeline ([`.github/workflows/release.yml`](../.github/workflows/release.yml)) that builds:

- `Oto_<version>_x64-setup.exe` (NSIS installer with bundled MSVC CRT runtime DLLs)
- `Oto_<version>_x64-portable.zip` (`Oto.exe` + bundled CRT DLLs — runs cleanly on a fresh Windows PC without installing VC++ Redistributables separately)
- `SHA256SUMS.txt` (SHA-256 verification checksums for all artifacts)

## Publishing a Release

1. Update the version in:
   - `apps/desktop/package.json`
   - `apps/desktop/src-tauri/Cargo.toml`
   - `apps/desktop/src-tauri/tauri.conf.json`
2. Commit and push to `main`:
   ```bash
   git add -A
   git commit -m "chore: release v0.2.0"
   git push origin main
   ```
3. Push a version tag starting with `v`:
   ```bash
   git tag v0.2.0
   git push origin v0.2.0
   ```
4. GitHub Actions will automatically compile Oto (with **Vulkan GPU acceleration** enabled for built-in Offline Whisper), test the workspace, and attach the installer, portable ZIP, and `SHA256SUMS.txt` to the new GitHub Release.

## Enabling In-App Update Checks

In **Oto → Settings → Updates & Diagnostics**, enter your repository slug (for example `yourname/oto`) and click **Check for updates** anytime to see if a newer tag has been published.
