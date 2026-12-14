# DashRoot project rules

Read this file before planning or changing project files. Keep it current as product decisions change.

## Product identity and scope

- Product name: **DashRoot**. Windows-only; do not add or retain a macOS product/build target.
- Product/developer display name: **Ashish Kumar**. Use DashRoot product identity in UI, executable/resource metadata, installer, settings paths, logs and Windows registrations.
- Windows 10 Pro is a first-class compatibility target. Test Windows 10 Pro 22H2/build 19045 x64 first, while keeping Windows 11 functional. Do not claim compatibility without runtime evidence.
- Keep Explorer as the Windows shell for the supported baseline. Shell replacement must remain disabled unless separately approved and demonstrated safe on Windows 10, including recovery.

## Local sharing replacement for Ferry

- Product direction: replace the user-facing Ferry feature with a unified local-sharing experience that transfers files both ways between the PC and Android through its built-in browser (no Android app), while retaining useful DashRoot-to-DashRoot transfers.
- Preserve Ferry's existing capabilities in the replacement: nearby peer discovery and selection, mutual pairing/trusted devices, visibility off/trusted/everyone for 10 minutes, incoming-transfer prompts and optional auto-accept for trusted peers, progress/notifications, configurable receive folder, and per-peer speed tests.
- Keep Android/browser transfer local to the same LAN (no cloud dependency) and make it clear when a device/network cannot be reached. Do not call this Google Quick Share or imply compatibility with its protocol.
- Keep existing DashRoot peer transfers encrypted. Browser mode must use a locally generated HTTPS certificate; show a clear certificate-warning note immediately below the QR code. Do not silently downgrade the existing encrypted-transfer guarantee.
- Treat existing Ferry setting keys and persisted trust data as compatibility-sensitive: define migration/continuity before renaming or removing them.

## Updates and network

- Do not implement application self-update checks, automatic update downloads, mandatory/forced update gates, update banners/toasts/screens, or prompts that block use until an application update is installed. Distribution updates are manual unless the owner explicitly changes this rule.
- Keep unrelated uses of the word “update” that describe ordinary state refreshes, settings mutations or file changes; remove only update-product functionality and its user-facing surfaces.
- Add-on catalog checks, update prompts, and the user's separate add-on auto-update setting are not application self-updating; preserve them unless explicitly requested otherwise.
- Core local file browsing and operations must work offline. No analytics, telemetry, startup network request, or hidden remote dependency.
- Any optional feature that contacts a network must be explicit, documented at the point of use, bounded by a timeout, and fail gracefully offline. Do not transmit local paths or personal data without a clear user action and consent.

## Performance and correctness

- Favor low idle memory, low background CPU, responsive startup and non-blocking UI. Never trade correctness, data safety or accessibility for a benchmark result.
- Measure before optimizing. Record reproducible startup/idle-memory, 1k/100k-item folder, search, preview and file-operation baselines on identified hardware/OS builds. Avoid unbounded caches, polling and unnecessary background workers.
- Keep filesystem and network I/O off the UI thread. Preserve cancellation, conflict handling, error reporting and safe rollback for operations.
- Add or update focused tests for every behavior change. Run formatting, relevant tests and builds where the current host supports them; clearly report tests not run and why.

## Branding, licensing and repository hygiene

- Do not add unnecessary contribution templates, marketing pages, duplicated documentation or generated build output. Retain files needed to compile, run, test, package, localize, or legally distribute the application.
- Replace obsolete product-facing names, URLs and developer-facing labels with the approved DashRoot identity only after tracing their runtime role. Do not blindly replace identifiers used for persisted data, IPC, COM registration or Windows shell integration; define compatibility/migration behavior first.
- Include an MIT license notice for DashRoot contributions naming Ashish Kumar. Preserve all copyright/license notices required for incorporated code and third-party components; do not misstate authorship or remove required notices.
- Keep secrets, tokens, user data, machine-specific paths and local test artifacts out of source control.
