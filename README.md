# DashRoot

A Windows file explorer focused on Windows 10 compatibility, responsiveness, and low resource use.

This project is under active development. Windows 10 Pro 22H2 (build 19045, x64) is the initial compatibility target. Windows 11 behavior is also being checked. The application is not yet certified for either target.

## Windows release build and test artifact

The `arena/faa8bc61-dashroot` branch runs the CI workflow on pushes. When its Windows x64 release build succeeds, download the `dashroot-windows-x64` artifact from that GitHub Actions run. Keep `dashroot.exe` and `dashroot_dialog.dll` together when testing; the workflow also includes the project license. Failed build or test jobs publish compiler diagnostics in their check annotations.
