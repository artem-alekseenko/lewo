# Upgrade the Lewo build toolchain to Node.js 26.14.0 LTS

Update the active Node.js pins for the web build, generated account-policy contracts, and GitHub Actions. Integrate this feature into Lewo PR #2. The starting revision is `32f44583cb2da317ad6c2af62b9bf2a37bebb8ed`.

The [official release](https://nodejs.org/en/blog/release/v26.14.0) pins Node.js `26.14.0`. Docker Hub's official multi-platform manifest for `node:26.14.0-bookworm-slim` was verified as `sha256:c54438ba7af5c051f986abcbd084d07111a0c442343f3c27941806a4dddcb57c`.

- Restore the historical T297 release evidence before the Node.js upgrade. The local build in `a150545` replaced its digest. Restore the exact historical file from `432234c0181af7e1c1ca150708d578ab712d75ea` so it agrees with the preserved browser and accessibility evidence.
- Pin the web manifest, lockfile and digest-pinned web build stage to Node.js 26.14.0. Preserve dependency resolutions, including the reviewed `websocket-driver 0.8.3` fix.
- Pin account-policy contract verification and its manifest metadata to the same Node.js version. Preserve the exact-version guard and require reproducible generated output.
- Align CI and production candidate scan jobs and their wiring assertions. Preserve the same workflow triggers, permissions, test suites, and release routing.
- Document the active pin in the developer instructions and account-policy requirement.

Use normal CPU speed. Execute build and test checks locally, then leave publication and v1 release to the separate PR integration. The protocol and production configuration are outside this feature.
