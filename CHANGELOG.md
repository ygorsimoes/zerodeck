# Changelog

## [0.1.8](https://github.com/ygorsimoes/zerodeck/compare/v0.1.7...v0.1.8) (2026-12-04)


### ✨ Features

* **cef:** supervise Steam injection with bounded recovery ([868d3f9](https://github.com/ygorsimoes/zerodeck/commit/868d3f9a849f27a158fa44ef20e77297f3c04e00))
* **cef:** supervise Steam injection with bounded recovery ([64663b2](https://github.com/ygorsimoes/zerodeck/commit/64663b23f71e77567b18d291959e4bd1cfc5bfbb))
* **ctl:** harden doctor, stream installs, and record ADRs ([#39](https://github.com/ygorsimoes/zerodeck/issues/39)) ([18619f7](https://github.com/ygorsimoes/zerodeck/commit/18619f7e634b89e69074e820b0e221a4c31a6f2a))
* **diagnostics:** add safe mode, doctor, and panel diagnostics ([#37](https://github.com/ygorsimoes/zerodeck/issues/37)) ([d80f2be](https://github.com/ygorsimoes/zerodeck/commit/d80f2be1bc29346c12101fd9777412f7ec69a2a6))
* **foundation:** ZeroDeck Rust monorepo, Python plugin host, TS 7 frontend & Docker setup ([#1](https://github.com/ygorsimoes/zerodeck/issues/1)) ([ccfa3c9](https://github.com/ygorsimoes/zerodeck/commit/ccfa3c93d80b58744d6f5b48788481e018b1d149))
* **frontend:** add plugin diagnostics and the API v2 file picker ([2e56bc6](https://github.com/ygorsimoes/zerodeck/commit/2e56bc64d6828b354bdcaf2b0674104a3879b6ab))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([f7a89ca](https://github.com/ygorsimoes/zerodeck/commit/f7a89ca9411509d79372e34f039ea61cf0b23102))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([5fbdf25](https://github.com/ygorsimoes/zerodeck/commit/5fbdf250a72c8e8613b57361155076728f48bcc0))
* harden plugin runtime and Steam compatibility ([#42](https://github.com/ygorsimoes/zerodeck/issues/42)) ([9556abf](https://github.com/ygorsimoes/zerodeck/commit/9556abfe66c2049d5c54e1ecab3ab03bc780a601))
* harden Steam Deck first use, add the public CLI and preview installs ([#54](https://github.com/ygorsimoes/zerodeck/issues/54)) ([a2617d0](https://github.com/ygorsimoes/zerodeck/commit/a2617d065bcdedad2af8ef07e9eaad3bc955a8d8))
* harden Steam Deck first-use and preview lifecycle ([#55](https://github.com/ygorsimoes/zerodeck/issues/55)) ([31b2b36](https://github.com/ygorsimoes/zerodeck/commit/31b2b36c75ad8180839a00ab48ec0b7b0f4b3bc5))
* **operations:** add verified backup/restore and shorten the PR VM gate ([#38](https://github.com/ygorsimoes/zerodeck/issues/38)) ([905e374](https://github.com/ygorsimoes/zerodeck/commit/905e37417dbf975e7d5d490adb997374f3deb958))
* **panel:** show signed update status and reorganize the panel ([#41](https://github.com/ygorsimoes/zerodeck/issues/41)) ([7ece423](https://github.com/ygorsimoes/zerodeck/commit/7ece4233599c5c6cc3b920575fe6ccc2d90e03c1))
* **plugin-host:** implement Phase 2 supervisor, privilege isolation, and Python parity ([#16](https://github.com/ygorsimoes/zerodeck/issues/16)) ([83eaa77](https://github.com/ygorsimoes/zerodeck/commit/83eaa7705e43d7a669b378bf029e7c1f664da731))
* **plugins:** enforce privileged launches and qualify Stable releases ([#24](https://github.com/ygorsimoes/zerodeck/issues/24)) ([940d6be](https://github.com/ygorsimoes/zerodeck/commit/940d6beed050cfce422c6965a6f210015a168d6e))
* **plugins:** report per-worker resource usage in the panel ([#40](https://github.com/ygorsimoes/zerodeck/issues/40)) ([fdafacf](https://github.com/ygorsimoes/zerodeck/commit/fdafacfb6ff0ca680268e324ed6a4c9248f0f8f1))
* **plugins:** support verified administrator-controlled adoption ([582f23a](https://github.com/ygorsimoes/zerodeck/commit/582f23ae403956705473d9cc2fdfedf1733001c9))
* **qam:** add plugin panel with loader and CEF status ([9c3f4dc](https://github.com/ygorsimoes/zerodeck/commit/9c3f4dc989c0a71660a7f8396354d7f862a332b6))
* **qam:** add plugin panel with loader and CEF status ([40fda16](https://github.com/ygorsimoes/zerodeck/commit/40fda16a8f553287502d101f89134dd6c4c983bf))
* **release:** configure Release Please, GHCR/tarball publishing, PR lint, and OSS docs ([#7](https://github.com/ygorsimoes/zerodeck/issues/7)) ([18d4c01](https://github.com/ygorsimoes/zerodeck/commit/18d4c016244022c7fbfa2eb96a83f0d8fb5bcc63))
* **server,core:** implement Phase 3 full server, FilePicker, and plugin installer ([69e6cd1](https://github.com/ygorsimoes/zerodeck/commit/69e6cd1ac43578eaff85d85ec99d76e31a201c90))
* stabilize release, CI, and Steam integration ([bab59f1](https://github.com/ygorsimoes/zerodeck/commit/bab59f1c7e9cd361f76e9297c98ee79f7672b0eb))
* **steam-deck:** simplify install and document Steam compatibility ([#43](https://github.com/ygorsimoes/zerodeck/issues/43)) ([2fe372d](https://github.com/ygorsimoes/zerodeck/commit/2fe372d5ad72687b87f1c74d3639d592b213cc1c))
* **steam:** report runtime capability and bootstrap native ESM clients ([#44](https://github.com/ygorsimoes/zerodeck/issues/44)) ([629b190](https://github.com/ygorsimoes/zerodeck/commit/629b190a02002e16b98574793f58d4ebf15cc713))
* **updater:** add native update, recovery and CI-signed release channels ([#23](https://github.com/ygorsimoes/zerodeck/issues/23)) ([6737c80](https://github.com/ygorsimoes/zerodeck/commit/6737c808bdb47c253088161549d10ba0031f8cab))


### 🐛 Bug Fixes

* address the whole-branch review ([dbe2253](https://github.com/ygorsimoes/zerodeck/commit/dbe22536a7965bced7933bf6702d1d758f8b4b4d))
* all-or-nothing plugin extraction, WebSocket limits/keepalive/FULL_SYNC, reconnect backoff ([#11](https://github.com/ygorsimoes/zerodeck/issues/11)) ([72cc07f](https://github.com/ygorsimoes/zerodeck/commit/72cc07fdb3b9af08b066bc75c0e630653c4a9d5e))
* block DNS rebinding, redact auth token, harden atomic writes and CI ([#10](https://github.com/ygorsimoes/zerodeck/issues/10)) ([8b5cd49](https://github.com/ygorsimoes/zerodeck/commit/8b5cd49e3a49f0be85b5d90a9430f2de29f11e6d))
* **cef:** bootstrap Steam globals and require confirmed QAM ([7c6b314](https://github.com/ygorsimoes/zerodeck/commit/7c6b3145cd0744b4a640ba96563700799cf3b13f))
* **cef:** recover failed bootstrap attempts in the same page ([3e64dea](https://github.com/ygorsimoes/zerodeck/commit/3e64dea1880dd2e14aad8c905511427c4e067553))
* **ci:** allow draft qualification to read the release ([#60](https://github.com/ygorsimoes/zerodeck/issues/60)) ([a5d4bf9](https://github.com/ygorsimoes/zerodeck/commit/a5d4bf9274554eabefcad6c85d3a9c439f95dc55))
* **ci:** install the smoke fixtures as container root ([45cc108](https://github.com/ygorsimoes/zerodeck/commit/45cc1082ae693d44490a9a5a070f0fe7b8580a0d))
* close out review findings (auth on /ws and /fetch, frontend boot retry, fuzzing, release provenance) ([#14](https://github.com/ygorsimoes/zerodeck/issues/14)) ([8a0efd2](https://github.com/ygorsimoes/zerodeck/commit/8a0efd2a53f8650eb92d3e19b0e516866926066d))
* close the review findings before merging ([52969b2](https://github.com/ygorsimoes/zerodeck/commit/52969b27a2d43077ac419eb2dd0a352a09e7d0a3))
* **deps:** update ed25519-dalek to 3.0.0 for RUSTSEC-2026-0620 ([#34](https://github.com/ygorsimoes/zerodeck/issues/34)) ([8b225ae](https://github.com/ygorsimoes/zerodeck/commit/8b225aed19dd202d955088cc931d587cb0bb9d9a))
* **frontend:** discard stale plugin loads and evaluate legacy bundles correctly ([6b55c52](https://github.com/ygorsimoes/zerodeck/commit/6b55c5251e6a1b53cbc29864c7e209bcb2708c22))
* **frontend:** reconcile plugin inventory and deduplicate initialization ([f21e157](https://github.com/ygorsimoes/zerodeck/commit/f21e157651d72db44895e5312431f2f6b17c9472))
* **frontend:** reject invalid calls and ignore superseded sockets ([4a2883d](https://github.com/ygorsimoes/zerodeck/commit/4a2883d7c9ed3f9259cfe15f69cd6e003611184f))
* harden first install, Steam panel fallback, and release gating ([#58](https://github.com/ygorsimoes/zerodeck/issues/58)) ([fa9231f](https://github.com/ygorsimoes/zerodeck/commit/fa9231f722ac7f0945db95e17f93fece643df64f))
* harden plugin discovery, Python worker IPC, WS reconnect, and systemd unit ([#9](https://github.com/ygorsimoes/zerodeck/issues/9)) ([13bd2ea](https://github.com/ygorsimoes/zerodeck/commit/13bd2eaa06843c43fe496c7f1a3259a964a57ecb))
* **installer:** harden Steam Deck install and qualification gate ([e9f89ad](https://github.com/ygorsimoes/zerodeck/commit/e9f89ad3bf3bf3f53729947c0a2c9069a094f264))
* IPv6/hostname binding and healthcheck, deterministic discovery, daemon e2e tests, CI Python matrix ([#12](https://github.com/ygorsimoes/zerodeck/issues/12)) ([54b592a](https://github.com/ygorsimoes/zerodeck/commit/54b592ae0ec7127f2b9b800962ec37dc5e711b38))
* **py-host:** report exception type and traceback for failed plugin calls ([#13](https://github.com/ygorsimoes/zerodeck/issues/13)) ([e5812c5](https://github.com/ygorsimoes/zerodeck/commit/e5812c5b87bb99ee51f7e5cd4aae23b306a88c54))
* **release:** download draft assets through the asset endpoint ([#62](https://github.com/ygorsimoes/zerodeck/issues/62)) ([e3f57d6](https://github.com/ygorsimoes/zerodeck/commit/e3f57d62c3af97c4a19a6e1fbd1ea8c1a9fb0651))
* **release:** follow release API order for Testing ([a22bc36](https://github.com/ygorsimoes/zerodeck/commit/a22bc36be8bec89ce116a99ead171e19a69f07e0))
* **release:** keep publishing without admin-only policy reads ([4b85dc1](https://github.com/ygorsimoes/zerodeck/commit/4b85dc10a0868b9b4fc7d5193d039f29e20592db))
* **release:** synchronize Rust lockfiles on automated version bumps ([0a247c6](https://github.com/ygorsimoes/zerodeck/commit/0a247c6a2e9a8007a6a6a8adb505ef3d438b25be))
* **release:** validate the bootstrap bundle and safe recovery path ([a31e6a8](https://github.com/ygorsimoes/zerodeck/commit/a31e6a88600330cd8b4e7a6281ca986eff2227d0))
* **release:** verify immutability after publishing when the policy is unreadable ([b001d77](https://github.com/ygorsimoes/zerodeck/commit/b001d7790caf392d64ff0e45dbe1c2c375c92c86))
* **runtime:** harden plugin loading, RPC timeouts, and updates ([#35](https://github.com/ygorsimoes/zerodeck/issues/35)) ([5e18575](https://github.com/ygorsimoes/zerodeck/commit/5e18575e9a5a04be5c7ba6199e300f2c31d96e49))
* security and robustness hardening ([#18](https://github.com/ygorsimoes/zerodeck/issues/18)) ([bd13577](https://github.com/ygorsimoes/zerodeck/commit/bd1357783f1bec934de5cae8db7de4bf8a59e415))
* **server:** make FULL_SYNC replays at-most-once for mutations ([9fc7ba6](https://github.com/ygorsimoes/zerodeck/commit/9fc7ba60e8e9f140a7e6fdcb598acaf96bfb3135))
* **server:** make FULL_SYNC replays at-most-once for mutations ([b72e9f6](https://github.com/ygorsimoes/zerodeck/commit/b72e9f6a40f6ccc76a1d7652f636c40908785404))


### ⚡ Performance Improvements

* **ci:** reduce redundant setup and report validation timings ([25f80c9](https://github.com/ygorsimoes/zerodeck/commit/25f80c90eb98d8c2c7fc670b0359e03e4cdea856))
* measure a worker workload outside the empty-plugin baseline ([18ea58e](https://github.com/ygorsimoes/zerodeck/commit/18ea58eeb6ed1d09f9e199cf189050d7e5929add))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([35821e2](https://github.com/ygorsimoes/zerodeck/commit/35821e26e7ff3b229c9fda01be93352afb81e9f5))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([d7b5aca](https://github.com/ygorsimoes/zerodeck/commit/d7b5aca46601ab9994714d7b2321393eada3c704))
* stop blocking the async runtime ([#19](https://github.com/ygorsimoes/zerodeck/issues/19)) ([cd768dc](https://github.com/ygorsimoes/zerodeck/commit/cd768dc60bd1543188cf370eb58ac9fe302cd4f0))


### 📚 Documentation

* add ZeroDeck foundation design spec and implementation plan ([2c8fafc](https://github.com/ygorsimoes/zerodeck/commit/2c8fafcbae19b8b6f0b9c103d30dc6f67cc0ad13))
* record the stabilization outcome and the runtime check ([05dfcec](https://github.com/ygorsimoes/zerodeck/commit/05dfceca7a5bf349058ac50e48c59b05eff7b8d8))
* reflect the completed Phase 4 implementation surface ([e36196a](https://github.com/ygorsimoes/zerodeck/commit/e36196a90bb174ac79eb29ad357f61940c786a0e))
* **release:** make on-device validation optional ([8574b0d](https://github.com/ygorsimoes/zerodeck/commit/8574b0df88f9c88e28e7e3636fdc5db63a91c1a4))
* **security:** record assets, trust boundaries and residual risks ([#36](https://github.com/ygorsimoes/zerodeck/issues/36)) ([d288f80](https://github.com/ygorsimoes/zerodeck/commit/d288f80a265698d9fdbb02f88d41dad18219d54b))
* **update:** gate Steam Deck Stable on hardware qualification ([1005f8d](https://github.com/ygorsimoes/zerodeck/commit/1005f8d85d133382cc3dd7899f3d7d8d9db8e337))

## [0.1.7](https://github.com/ygorsimoes/zerodeck/compare/v0.1.6...v0.1.7) (2026-12-04)


### ✨ Features

* **cef:** supervise Steam injection with bounded recovery ([868d3f9](https://github.com/ygorsimoes/zerodeck/commit/868d3f9a849f27a158fa44ef20e77297f3c04e00))
* **cef:** supervise Steam injection with bounded recovery ([64663b2](https://github.com/ygorsimoes/zerodeck/commit/64663b23f71e77567b18d291959e4bd1cfc5bfbb))
* **ctl:** harden doctor, stream installs, and record ADRs ([#39](https://github.com/ygorsimoes/zerodeck/issues/39)) ([18619f7](https://github.com/ygorsimoes/zerodeck/commit/18619f7e634b89e69074e820b0e221a4c31a6f2a))
* **diagnostics:** add safe mode, doctor, and panel diagnostics ([#37](https://github.com/ygorsimoes/zerodeck/issues/37)) ([d80f2be](https://github.com/ygorsimoes/zerodeck/commit/d80f2be1bc29346c12101fd9777412f7ec69a2a6))
* **foundation:** ZeroDeck Rust monorepo, Python plugin host, TS 7 frontend & Docker setup ([#1](https://github.com/ygorsimoes/zerodeck/issues/1)) ([ccfa3c9](https://github.com/ygorsimoes/zerodeck/commit/ccfa3c93d80b58744d6f5b48788481e018b1d149))
* **frontend:** add plugin diagnostics and the API v2 file picker ([2e56bc6](https://github.com/ygorsimoes/zerodeck/commit/2e56bc64d6828b354bdcaf2b0674104a3879b6ab))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([f7a89ca](https://github.com/ygorsimoes/zerodeck/commit/f7a89ca9411509d79372e34f039ea61cf0b23102))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([5fbdf25](https://github.com/ygorsimoes/zerodeck/commit/5fbdf250a72c8e8613b57361155076728f48bcc0))
* harden plugin runtime and Steam compatibility ([#42](https://github.com/ygorsimoes/zerodeck/issues/42)) ([9556abf](https://github.com/ygorsimoes/zerodeck/commit/9556abfe66c2049d5c54e1ecab3ab03bc780a601))
* harden Steam Deck first use, add the public CLI and preview installs ([#54](https://github.com/ygorsimoes/zerodeck/issues/54)) ([a2617d0](https://github.com/ygorsimoes/zerodeck/commit/a2617d065bcdedad2af8ef07e9eaad3bc955a8d8))
* harden Steam Deck first-use and preview lifecycle ([#55](https://github.com/ygorsimoes/zerodeck/issues/55)) ([31b2b36](https://github.com/ygorsimoes/zerodeck/commit/31b2b36c75ad8180839a00ab48ec0b7b0f4b3bc5))
* **operations:** add verified backup/restore and shorten the PR VM gate ([#38](https://github.com/ygorsimoes/zerodeck/issues/38)) ([905e374](https://github.com/ygorsimoes/zerodeck/commit/905e37417dbf975e7d5d490adb997374f3deb958))
* **panel:** show signed update status and reorganize the panel ([#41](https://github.com/ygorsimoes/zerodeck/issues/41)) ([7ece423](https://github.com/ygorsimoes/zerodeck/commit/7ece4233599c5c6cc3b920575fe6ccc2d90e03c1))
* **plugin-host:** implement Phase 2 supervisor, privilege isolation, and Python parity ([#16](https://github.com/ygorsimoes/zerodeck/issues/16)) ([83eaa77](https://github.com/ygorsimoes/zerodeck/commit/83eaa7705e43d7a669b378bf029e7c1f664da731))
* **plugins:** enforce privileged launches and qualify Stable releases ([#24](https://github.com/ygorsimoes/zerodeck/issues/24)) ([940d6be](https://github.com/ygorsimoes/zerodeck/commit/940d6beed050cfce422c6965a6f210015a168d6e))
* **plugins:** report per-worker resource usage in the panel ([#40](https://github.com/ygorsimoes/zerodeck/issues/40)) ([fdafacf](https://github.com/ygorsimoes/zerodeck/commit/fdafacfb6ff0ca680268e324ed6a4c9248f0f8f1))
* **plugins:** support verified administrator-controlled adoption ([582f23a](https://github.com/ygorsimoes/zerodeck/commit/582f23ae403956705473d9cc2fdfedf1733001c9))
* **qam:** add plugin panel with loader and CEF status ([9c3f4dc](https://github.com/ygorsimoes/zerodeck/commit/9c3f4dc989c0a71660a7f8396354d7f862a332b6))
* **qam:** add plugin panel with loader and CEF status ([40fda16](https://github.com/ygorsimoes/zerodeck/commit/40fda16a8f553287502d101f89134dd6c4c983bf))
* **release:** configure Release Please, GHCR/tarball publishing, PR lint, and OSS docs ([#7](https://github.com/ygorsimoes/zerodeck/issues/7)) ([18d4c01](https://github.com/ygorsimoes/zerodeck/commit/18d4c016244022c7fbfa2eb96a83f0d8fb5bcc63))
* **server,core:** implement Phase 3 full server, FilePicker, and plugin installer ([69e6cd1](https://github.com/ygorsimoes/zerodeck/commit/69e6cd1ac43578eaff85d85ec99d76e31a201c90))
* stabilize release, CI, and Steam integration ([bab59f1](https://github.com/ygorsimoes/zerodeck/commit/bab59f1c7e9cd361f76e9297c98ee79f7672b0eb))
* **steam-deck:** simplify install and document Steam compatibility ([#43](https://github.com/ygorsimoes/zerodeck/issues/43)) ([2fe372d](https://github.com/ygorsimoes/zerodeck/commit/2fe372d5ad72687b87f1c74d3639d592b213cc1c))
* **steam:** report runtime capability and bootstrap native ESM clients ([#44](https://github.com/ygorsimoes/zerodeck/issues/44)) ([629b190](https://github.com/ygorsimoes/zerodeck/commit/629b190a02002e16b98574793f58d4ebf15cc713))
* **updater:** add native update, recovery and CI-signed release channels ([#23](https://github.com/ygorsimoes/zerodeck/issues/23)) ([6737c80](https://github.com/ygorsimoes/zerodeck/commit/6737c808bdb47c253088161549d10ba0031f8cab))


### 🐛 Bug Fixes

* address the whole-branch review ([dbe2253](https://github.com/ygorsimoes/zerodeck/commit/dbe22536a7965bced7933bf6702d1d758f8b4b4d))
* all-or-nothing plugin extraction, WebSocket limits/keepalive/FULL_SYNC, reconnect backoff ([#11](https://github.com/ygorsimoes/zerodeck/issues/11)) ([72cc07f](https://github.com/ygorsimoes/zerodeck/commit/72cc07fdb3b9af08b066bc75c0e630653c4a9d5e))
* block DNS rebinding, redact auth token, harden atomic writes and CI ([#10](https://github.com/ygorsimoes/zerodeck/issues/10)) ([8b5cd49](https://github.com/ygorsimoes/zerodeck/commit/8b5cd49e3a49f0be85b5d90a9430f2de29f11e6d))
* **cef:** bootstrap Steam globals and require confirmed QAM ([7c6b314](https://github.com/ygorsimoes/zerodeck/commit/7c6b3145cd0744b4a640ba96563700799cf3b13f))
* **cef:** recover failed bootstrap attempts in the same page ([3e64dea](https://github.com/ygorsimoes/zerodeck/commit/3e64dea1880dd2e14aad8c905511427c4e067553))
* **ci:** allow draft qualification to read the release ([#60](https://github.com/ygorsimoes/zerodeck/issues/60)) ([a5d4bf9](https://github.com/ygorsimoes/zerodeck/commit/a5d4bf9274554eabefcad6c85d3a9c439f95dc55))
* **ci:** install the smoke fixtures as container root ([45cc108](https://github.com/ygorsimoes/zerodeck/commit/45cc1082ae693d44490a9a5a070f0fe7b8580a0d))
* close out review findings (auth on /ws and /fetch, frontend boot retry, fuzzing, release provenance) ([#14](https://github.com/ygorsimoes/zerodeck/issues/14)) ([8a0efd2](https://github.com/ygorsimoes/zerodeck/commit/8a0efd2a53f8650eb92d3e19b0e516866926066d))
* close the review findings before merging ([52969b2](https://github.com/ygorsimoes/zerodeck/commit/52969b27a2d43077ac419eb2dd0a352a09e7d0a3))
* **deps:** update ed25519-dalek to 3.0.0 for RUSTSEC-2026-0620 ([#34](https://github.com/ygorsimoes/zerodeck/issues/34)) ([8b225ae](https://github.com/ygorsimoes/zerodeck/commit/8b225aed19dd202d955088cc931d587cb0bb9d9a))
* **frontend:** discard stale plugin loads and evaluate legacy bundles correctly ([6b55c52](https://github.com/ygorsimoes/zerodeck/commit/6b55c5251e6a1b53cbc29864c7e209bcb2708c22))
* **frontend:** reconcile plugin inventory and deduplicate initialization ([f21e157](https://github.com/ygorsimoes/zerodeck/commit/f21e157651d72db44895e5312431f2f6b17c9472))
* **frontend:** reject invalid calls and ignore superseded sockets ([4a2883d](https://github.com/ygorsimoes/zerodeck/commit/4a2883d7c9ed3f9259cfe15f69cd6e003611184f))
* harden first install, Steam panel fallback, and release gating ([#58](https://github.com/ygorsimoes/zerodeck/issues/58)) ([fa9231f](https://github.com/ygorsimoes/zerodeck/commit/fa9231f722ac7f0945db95e17f93fece643df64f))
* harden plugin discovery, Python worker IPC, WS reconnect, and systemd unit ([#9](https://github.com/ygorsimoes/zerodeck/issues/9)) ([13bd2ea](https://github.com/ygorsimoes/zerodeck/commit/13bd2eaa06843c43fe496c7f1a3259a964a57ecb))
* **installer:** harden Steam Deck install and qualification gate ([e9f89ad](https://github.com/ygorsimoes/zerodeck/commit/e9f89ad3bf3bf3f53729947c0a2c9069a094f264))
* IPv6/hostname binding and healthcheck, deterministic discovery, daemon e2e tests, CI Python matrix ([#12](https://github.com/ygorsimoes/zerodeck/issues/12)) ([54b592a](https://github.com/ygorsimoes/zerodeck/commit/54b592ae0ec7127f2b9b800962ec37dc5e711b38))
* **py-host:** report exception type and traceback for failed plugin calls ([#13](https://github.com/ygorsimoes/zerodeck/issues/13)) ([e5812c5](https://github.com/ygorsimoes/zerodeck/commit/e5812c5b87bb99ee51f7e5cd4aae23b306a88c54))
* **release:** download draft assets through the asset endpoint ([#62](https://github.com/ygorsimoes/zerodeck/issues/62)) ([e3f57d6](https://github.com/ygorsimoes/zerodeck/commit/e3f57d62c3af97c4a19a6e1fbd1ea8c1a9fb0651))
* **release:** follow release API order for Testing ([a22bc36](https://github.com/ygorsimoes/zerodeck/commit/a22bc36be8bec89ce116a99ead171e19a69f07e0))
* **release:** keep publishing without admin-only policy reads ([4b85dc1](https://github.com/ygorsimoes/zerodeck/commit/4b85dc10a0868b9b4fc7d5193d039f29e20592db))
* **release:** synchronize Rust lockfiles on automated version bumps ([0a247c6](https://github.com/ygorsimoes/zerodeck/commit/0a247c6a2e9a8007a6a6a8adb505ef3d438b25be))
* **release:** validate the bootstrap bundle and safe recovery path ([a31e6a8](https://github.com/ygorsimoes/zerodeck/commit/a31e6a88600330cd8b4e7a6281ca986eff2227d0))
* **release:** verify immutability after publishing when the policy is unreadable ([b001d77](https://github.com/ygorsimoes/zerodeck/commit/b001d7790caf392d64ff0e45dbe1c2c375c92c86))
* **runtime:** harden plugin loading, RPC timeouts, and updates ([#35](https://github.com/ygorsimoes/zerodeck/issues/35)) ([5e18575](https://github.com/ygorsimoes/zerodeck/commit/5e18575e9a5a04be5c7ba6199e300f2c31d96e49))
* security and robustness hardening ([#18](https://github.com/ygorsimoes/zerodeck/issues/18)) ([bd13577](https://github.com/ygorsimoes/zerodeck/commit/bd1357783f1bec934de5cae8db7de4bf8a59e415))
* **server:** make FULL_SYNC replays at-most-once for mutations ([9fc7ba6](https://github.com/ygorsimoes/zerodeck/commit/9fc7ba60e8e9f140a7e6fdcb598acaf96bfb3135))
* **server:** make FULL_SYNC replays at-most-once for mutations ([b72e9f6](https://github.com/ygorsimoes/zerodeck/commit/b72e9f6a40f6ccc76a1d7652f636c40908785404))


### ⚡ Performance Improvements

* **ci:** reduce redundant setup and report validation timings ([25f80c9](https://github.com/ygorsimoes/zerodeck/commit/25f80c90eb98d8c2c7fc670b0359e03e4cdea856))
* measure a worker workload outside the empty-plugin baseline ([18ea58e](https://github.com/ygorsimoes/zerodeck/commit/18ea58eeb6ed1d09f9e199cf189050d7e5929add))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([35821e2](https://github.com/ygorsimoes/zerodeck/commit/35821e26e7ff3b229c9fda01be93352afb81e9f5))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([d7b5aca](https://github.com/ygorsimoes/zerodeck/commit/d7b5aca46601ab9994714d7b2321393eada3c704))
* stop blocking the async runtime ([#19](https://github.com/ygorsimoes/zerodeck/issues/19)) ([cd768dc](https://github.com/ygorsimoes/zerodeck/commit/cd768dc60bd1543188cf370eb58ac9fe302cd4f0))


### 📚 Documentation

* add ZeroDeck foundation design spec and implementation plan ([2c8fafc](https://github.com/ygorsimoes/zerodeck/commit/2c8fafcbae19b8b6f0b9c103d30dc6f67cc0ad13))
* record the stabilization outcome and the runtime check ([05dfcec](https://github.com/ygorsimoes/zerodeck/commit/05dfceca7a5bf349058ac50e48c59b05eff7b8d8))
* reflect the completed Phase 4 implementation surface ([e36196a](https://github.com/ygorsimoes/zerodeck/commit/e36196a90bb174ac79eb29ad357f61940c786a0e))
* **release:** make on-device validation optional ([8574b0d](https://github.com/ygorsimoes/zerodeck/commit/8574b0df88f9c88e28e7e3636fdc5db63a91c1a4))
* **security:** record assets, trust boundaries and residual risks ([#36](https://github.com/ygorsimoes/zerodeck/issues/36)) ([d288f80](https://github.com/ygorsimoes/zerodeck/commit/d288f80a265698d9fdbb02f88d41dad18219d54b))
* **update:** gate Steam Deck Stable on hardware qualification ([1005f8d](https://github.com/ygorsimoes/zerodeck/commit/1005f8d85d133382cc3dd7899f3d7d8d9db8e337))

## [0.1.6](https://github.com/ygorsimoes/zerodeck/compare/v0.1.5...v0.1.6) (2026-12-04)


### ✨ Features

* **cef:** supervise Steam injection with bounded recovery ([868d3f9](https://github.com/ygorsimoes/zerodeck/commit/868d3f9a849f27a158fa44ef20e77297f3c04e00))
* **cef:** supervise Steam injection with bounded recovery ([64663b2](https://github.com/ygorsimoes/zerodeck/commit/64663b23f71e77567b18d291959e4bd1cfc5bfbb))
* **ctl:** harden doctor, stream installs, and record ADRs ([#39](https://github.com/ygorsimoes/zerodeck/issues/39)) ([18619f7](https://github.com/ygorsimoes/zerodeck/commit/18619f7e634b89e69074e820b0e221a4c31a6f2a))
* **diagnostics:** add safe mode, doctor, and panel diagnostics ([#37](https://github.com/ygorsimoes/zerodeck/issues/37)) ([d80f2be](https://github.com/ygorsimoes/zerodeck/commit/d80f2be1bc29346c12101fd9777412f7ec69a2a6))
* **foundation:** ZeroDeck Rust monorepo, Python plugin host, TS 7 frontend & Docker setup ([#1](https://github.com/ygorsimoes/zerodeck/issues/1)) ([ccfa3c9](https://github.com/ygorsimoes/zerodeck/commit/ccfa3c93d80b58744d6f5b48788481e018b1d149))
* **frontend:** add plugin diagnostics and the API v2 file picker ([2e56bc6](https://github.com/ygorsimoes/zerodeck/commit/2e56bc64d6828b354bdcaf2b0674104a3879b6ab))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([f7a89ca](https://github.com/ygorsimoes/zerodeck/commit/f7a89ca9411509d79372e34f039ea61cf0b23102))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([5fbdf25](https://github.com/ygorsimoes/zerodeck/commit/5fbdf250a72c8e8613b57361155076728f48bcc0))
* harden plugin runtime and Steam compatibility ([#42](https://github.com/ygorsimoes/zerodeck/issues/42)) ([9556abf](https://github.com/ygorsimoes/zerodeck/commit/9556abfe66c2049d5c54e1ecab3ab03bc780a601))
* harden Steam Deck first use, add the public CLI and preview installs ([#54](https://github.com/ygorsimoes/zerodeck/issues/54)) ([a2617d0](https://github.com/ygorsimoes/zerodeck/commit/a2617d065bcdedad2af8ef07e9eaad3bc955a8d8))
* harden Steam Deck first-use and preview lifecycle ([#55](https://github.com/ygorsimoes/zerodeck/issues/55)) ([31b2b36](https://github.com/ygorsimoes/zerodeck/commit/31b2b36c75ad8180839a00ab48ec0b7b0f4b3bc5))
* **operations:** add verified backup/restore and shorten the PR VM gate ([#38](https://github.com/ygorsimoes/zerodeck/issues/38)) ([905e374](https://github.com/ygorsimoes/zerodeck/commit/905e37417dbf975e7d5d490adb997374f3deb958))
* **panel:** show signed update status and reorganize the panel ([#41](https://github.com/ygorsimoes/zerodeck/issues/41)) ([7ece423](https://github.com/ygorsimoes/zerodeck/commit/7ece4233599c5c6cc3b920575fe6ccc2d90e03c1))
* **plugin-host:** implement Phase 2 supervisor, privilege isolation, and Python parity ([#16](https://github.com/ygorsimoes/zerodeck/issues/16)) ([83eaa77](https://github.com/ygorsimoes/zerodeck/commit/83eaa7705e43d7a669b378bf029e7c1f664da731))
* **plugins:** enforce privileged launches and qualify Stable releases ([#24](https://github.com/ygorsimoes/zerodeck/issues/24)) ([940d6be](https://github.com/ygorsimoes/zerodeck/commit/940d6beed050cfce422c6965a6f210015a168d6e))
* **plugins:** report per-worker resource usage in the panel ([#40](https://github.com/ygorsimoes/zerodeck/issues/40)) ([fdafacf](https://github.com/ygorsimoes/zerodeck/commit/fdafacfb6ff0ca680268e324ed6a4c9248f0f8f1))
* **plugins:** support verified administrator-controlled adoption ([582f23a](https://github.com/ygorsimoes/zerodeck/commit/582f23ae403956705473d9cc2fdfedf1733001c9))
* **qam:** add plugin panel with loader and CEF status ([9c3f4dc](https://github.com/ygorsimoes/zerodeck/commit/9c3f4dc989c0a71660a7f8396354d7f862a332b6))
* **qam:** add plugin panel with loader and CEF status ([40fda16](https://github.com/ygorsimoes/zerodeck/commit/40fda16a8f553287502d101f89134dd6c4c983bf))
* **release:** configure Release Please, GHCR/tarball publishing, PR lint, and OSS docs ([#7](https://github.com/ygorsimoes/zerodeck/issues/7)) ([18d4c01](https://github.com/ygorsimoes/zerodeck/commit/18d4c016244022c7fbfa2eb96a83f0d8fb5bcc63))
* **server,core:** implement Phase 3 full server, FilePicker, and plugin installer ([69e6cd1](https://github.com/ygorsimoes/zerodeck/commit/69e6cd1ac43578eaff85d85ec99d76e31a201c90))
* stabilize release, CI, and Steam integration ([bab59f1](https://github.com/ygorsimoes/zerodeck/commit/bab59f1c7e9cd361f76e9297c98ee79f7672b0eb))
* **steam-deck:** simplify install and document Steam compatibility ([#43](https://github.com/ygorsimoes/zerodeck/issues/43)) ([2fe372d](https://github.com/ygorsimoes/zerodeck/commit/2fe372d5ad72687b87f1c74d3639d592b213cc1c))
* **steam:** report runtime capability and bootstrap native ESM clients ([#44](https://github.com/ygorsimoes/zerodeck/issues/44)) ([629b190](https://github.com/ygorsimoes/zerodeck/commit/629b190a02002e16b98574793f58d4ebf15cc713))
* **updater:** add native update, recovery and CI-signed release channels ([#23](https://github.com/ygorsimoes/zerodeck/issues/23)) ([6737c80](https://github.com/ygorsimoes/zerodeck/commit/6737c808bdb47c253088161549d10ba0031f8cab))


### 🐛 Bug Fixes

* address the whole-branch review ([dbe2253](https://github.com/ygorsimoes/zerodeck/commit/dbe22536a7965bced7933bf6702d1d758f8b4b4d))
* all-or-nothing plugin extraction, WebSocket limits/keepalive/FULL_SYNC, reconnect backoff ([#11](https://github.com/ygorsimoes/zerodeck/issues/11)) ([72cc07f](https://github.com/ygorsimoes/zerodeck/commit/72cc07fdb3b9af08b066bc75c0e630653c4a9d5e))
* block DNS rebinding, redact auth token, harden atomic writes and CI ([#10](https://github.com/ygorsimoes/zerodeck/issues/10)) ([8b5cd49](https://github.com/ygorsimoes/zerodeck/commit/8b5cd49e3a49f0be85b5d90a9430f2de29f11e6d))
* **cef:** bootstrap Steam globals and require confirmed QAM ([7c6b314](https://github.com/ygorsimoes/zerodeck/commit/7c6b3145cd0744b4a640ba96563700799cf3b13f))
* **cef:** recover failed bootstrap attempts in the same page ([3e64dea](https://github.com/ygorsimoes/zerodeck/commit/3e64dea1880dd2e14aad8c905511427c4e067553))
* **ci:** allow draft qualification to read the release ([#60](https://github.com/ygorsimoes/zerodeck/issues/60)) ([a5d4bf9](https://github.com/ygorsimoes/zerodeck/commit/a5d4bf9274554eabefcad6c85d3a9c439f95dc55))
* **ci:** install the smoke fixtures as container root ([45cc108](https://github.com/ygorsimoes/zerodeck/commit/45cc1082ae693d44490a9a5a070f0fe7b8580a0d))
* close out review findings (auth on /ws and /fetch, frontend boot retry, fuzzing, release provenance) ([#14](https://github.com/ygorsimoes/zerodeck/issues/14)) ([8a0efd2](https://github.com/ygorsimoes/zerodeck/commit/8a0efd2a53f8650eb92d3e19b0e516866926066d))
* close the review findings before merging ([52969b2](https://github.com/ygorsimoes/zerodeck/commit/52969b27a2d43077ac419eb2dd0a352a09e7d0a3))
* **deps:** update ed25519-dalek to 3.0.0 for RUSTSEC-2026-0620 ([#34](https://github.com/ygorsimoes/zerodeck/issues/34)) ([8b225ae](https://github.com/ygorsimoes/zerodeck/commit/8b225aed19dd202d955088cc931d587cb0bb9d9a))
* **frontend:** discard stale plugin loads and evaluate legacy bundles correctly ([6b55c52](https://github.com/ygorsimoes/zerodeck/commit/6b55c5251e6a1b53cbc29864c7e209bcb2708c22))
* **frontend:** reconcile plugin inventory and deduplicate initialization ([f21e157](https://github.com/ygorsimoes/zerodeck/commit/f21e157651d72db44895e5312431f2f6b17c9472))
* **frontend:** reject invalid calls and ignore superseded sockets ([4a2883d](https://github.com/ygorsimoes/zerodeck/commit/4a2883d7c9ed3f9259cfe15f69cd6e003611184f))
* harden first install, Steam panel fallback, and release gating ([#58](https://github.com/ygorsimoes/zerodeck/issues/58)) ([fa9231f](https://github.com/ygorsimoes/zerodeck/commit/fa9231f722ac7f0945db95e17f93fece643df64f))
* harden plugin discovery, Python worker IPC, WS reconnect, and systemd unit ([#9](https://github.com/ygorsimoes/zerodeck/issues/9)) ([13bd2ea](https://github.com/ygorsimoes/zerodeck/commit/13bd2eaa06843c43fe496c7f1a3259a964a57ecb))
* **installer:** harden Steam Deck install and qualification gate ([e9f89ad](https://github.com/ygorsimoes/zerodeck/commit/e9f89ad3bf3bf3f53729947c0a2c9069a094f264))
* IPv6/hostname binding and healthcheck, deterministic discovery, daemon e2e tests, CI Python matrix ([#12](https://github.com/ygorsimoes/zerodeck/issues/12)) ([54b592a](https://github.com/ygorsimoes/zerodeck/commit/54b592ae0ec7127f2b9b800962ec37dc5e711b38))
* **py-host:** report exception type and traceback for failed plugin calls ([#13](https://github.com/ygorsimoes/zerodeck/issues/13)) ([e5812c5](https://github.com/ygorsimoes/zerodeck/commit/e5812c5b87bb99ee51f7e5cd4aae23b306a88c54))
* **release:** follow release API order for Testing ([a22bc36](https://github.com/ygorsimoes/zerodeck/commit/a22bc36be8bec89ce116a99ead171e19a69f07e0))
* **release:** keep publishing without admin-only policy reads ([4b85dc1](https://github.com/ygorsimoes/zerodeck/commit/4b85dc10a0868b9b4fc7d5193d039f29e20592db))
* **release:** synchronize Rust lockfiles on automated version bumps ([0a247c6](https://github.com/ygorsimoes/zerodeck/commit/0a247c6a2e9a8007a6a6a8adb505ef3d438b25be))
* **release:** validate the bootstrap bundle and safe recovery path ([a31e6a8](https://github.com/ygorsimoes/zerodeck/commit/a31e6a88600330cd8b4e7a6281ca986eff2227d0))
* **release:** verify immutability after publishing when the policy is unreadable ([b001d77](https://github.com/ygorsimoes/zerodeck/commit/b001d7790caf392d64ff0e45dbe1c2c375c92c86))
* **runtime:** harden plugin loading, RPC timeouts, and updates ([#35](https://github.com/ygorsimoes/zerodeck/issues/35)) ([5e18575](https://github.com/ygorsimoes/zerodeck/commit/5e18575e9a5a04be5c7ba6199e300f2c31d96e49))
* security and robustness hardening ([#18](https://github.com/ygorsimoes/zerodeck/issues/18)) ([bd13577](https://github.com/ygorsimoes/zerodeck/commit/bd1357783f1bec934de5cae8db7de4bf8a59e415))
* **server:** make FULL_SYNC replays at-most-once for mutations ([9fc7ba6](https://github.com/ygorsimoes/zerodeck/commit/9fc7ba60e8e9f140a7e6fdcb598acaf96bfb3135))
* **server:** make FULL_SYNC replays at-most-once for mutations ([b72e9f6](https://github.com/ygorsimoes/zerodeck/commit/b72e9f6a40f6ccc76a1d7652f636c40908785404))


### ⚡ Performance Improvements

* **ci:** reduce redundant setup and report validation timings ([25f80c9](https://github.com/ygorsimoes/zerodeck/commit/25f80c90eb98d8c2c7fc670b0359e03e4cdea856))
* measure a worker workload outside the empty-plugin baseline ([18ea58e](https://github.com/ygorsimoes/zerodeck/commit/18ea58eeb6ed1d09f9e199cf189050d7e5929add))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([35821e2](https://github.com/ygorsimoes/zerodeck/commit/35821e26e7ff3b229c9fda01be93352afb81e9f5))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([d7b5aca](https://github.com/ygorsimoes/zerodeck/commit/d7b5aca46601ab9994714d7b2321393eada3c704))
* stop blocking the async runtime ([#19](https://github.com/ygorsimoes/zerodeck/issues/19)) ([cd768dc](https://github.com/ygorsimoes/zerodeck/commit/cd768dc60bd1543188cf370eb58ac9fe302cd4f0))


### 📚 Documentation

* add ZeroDeck foundation design spec and implementation plan ([2c8fafc](https://github.com/ygorsimoes/zerodeck/commit/2c8fafcbae19b8b6f0b9c103d30dc6f67cc0ad13))
* record the stabilization outcome and the runtime check ([05dfcec](https://github.com/ygorsimoes/zerodeck/commit/05dfceca7a5bf349058ac50e48c59b05eff7b8d8))
* reflect the completed Phase 4 implementation surface ([e36196a](https://github.com/ygorsimoes/zerodeck/commit/e36196a90bb174ac79eb29ad357f61940c786a0e))
* **release:** make on-device validation optional ([8574b0d](https://github.com/ygorsimoes/zerodeck/commit/8574b0df88f9c88e28e7e3636fdc5db63a91c1a4))
* **security:** record assets, trust boundaries and residual risks ([#36](https://github.com/ygorsimoes/zerodeck/issues/36)) ([d288f80](https://github.com/ygorsimoes/zerodeck/commit/d288f80a265698d9fdbb02f88d41dad18219d54b))
* **update:** gate Steam Deck Stable on hardware qualification ([1005f8d](https://github.com/ygorsimoes/zerodeck/commit/1005f8d85d133382cc3dd7899f3d7d8d9db8e337))

## [0.1.5](https://github.com/ygorsimoes/zerodeck/compare/v0.1.4...v0.1.5) (2026-12-04)


### 🐛 Bug Fixes

* harden first install, Steam panel fallback, and release gating ([#58](https://github.com/ygorsimoes/zerodeck/issues/58)) ([fa9231f](https://github.com/ygorsimoes/zerodeck/commit/fa9231f722ac7f0945db95e17f93fece643df64f))

## [0.1.4](https://github.com/ygorsimoes/zerodeck/compare/v0.1.3...v0.1.4) (2026-12-04)


### ✨ Features

* harden Steam Deck first use, add the public CLI and preview installs ([#54](https://github.com/ygorsimoes/zerodeck/issues/54)) ([a2617d0](https://github.com/ygorsimoes/zerodeck/commit/a2617d065bcdedad2af8ef07e9eaad3bc955a8d8))
* harden Steam Deck first-use and preview lifecycle ([#55](https://github.com/ygorsimoes/zerodeck/issues/55)) ([31b2b36](https://github.com/ygorsimoes/zerodeck/commit/31b2b36c75ad8180839a00ab48ec0b7b0f4b3bc5))

## [0.1.3](https://github.com/ygorsimoes/zerodeck/compare/v0.1.2...v0.1.3) (2026-12-03)


### 🐛 Bug Fixes

* **installer:** harden Steam Deck install and qualification gate ([e9f89ad](https://github.com/ygorsimoes/zerodeck/commit/e9f89ad3bf3bf3f53729947c0a2c9069a094f264))

## [0.1.2](https://github.com/ygorsimoes/zerodeck/compare/v0.1.1...v0.1.2) (2026-12-03)


### ✨ Features

* **ctl:** harden doctor, stream installs, and record ADRs ([#39](https://github.com/ygorsimoes/zerodeck/issues/39)) ([18619f7](https://github.com/ygorsimoes/zerodeck/commit/18619f7e634b89e69074e820b0e221a4c31a6f2a))
* **diagnostics:** add safe mode, doctor, and panel diagnostics ([#37](https://github.com/ygorsimoes/zerodeck/issues/37)) ([d80f2be](https://github.com/ygorsimoes/zerodeck/commit/d80f2be1bc29346c12101fd9777412f7ec69a2a6))
* harden plugin runtime and Steam compatibility ([#42](https://github.com/ygorsimoes/zerodeck/issues/42)) ([9556abf](https://github.com/ygorsimoes/zerodeck/commit/9556abfe66c2049d5c54e1ecab3ab03bc780a601))
* **operations:** add verified backup/restore and shorten the PR VM gate ([#38](https://github.com/ygorsimoes/zerodeck/issues/38)) ([905e374](https://github.com/ygorsimoes/zerodeck/commit/905e37417dbf975e7d5d490adb997374f3deb958))
* **panel:** show signed update status and reorganize the panel ([#41](https://github.com/ygorsimoes/zerodeck/issues/41)) ([7ece423](https://github.com/ygorsimoes/zerodeck/commit/7ece4233599c5c6cc3b920575fe6ccc2d90e03c1))
* **plugins:** report per-worker resource usage in the panel ([#40](https://github.com/ygorsimoes/zerodeck/issues/40)) ([fdafacf](https://github.com/ygorsimoes/zerodeck/commit/fdafacfb6ff0ca680268e324ed6a4c9248f0f8f1))
* **steam-deck:** simplify install and document Steam compatibility ([#43](https://github.com/ygorsimoes/zerodeck/issues/43)) ([2fe372d](https://github.com/ygorsimoes/zerodeck/commit/2fe372d5ad72687b87f1c74d3639d592b213cc1c))
* **steam:** report runtime capability and bootstrap native ESM clients ([#44](https://github.com/ygorsimoes/zerodeck/issues/44)) ([629b190](https://github.com/ygorsimoes/zerodeck/commit/629b190a02002e16b98574793f58d4ebf15cc713))


### 🐛 Bug Fixes

* **deps:** update ed25519-dalek to 3.0.0 for RUSTSEC-2026-0620 ([#34](https://github.com/ygorsimoes/zerodeck/issues/34)) ([8b225ae](https://github.com/ygorsimoes/zerodeck/commit/8b225aed19dd202d955088cc931d587cb0bb9d9a))
* **runtime:** harden plugin loading, RPC timeouts, and updates ([#35](https://github.com/ygorsimoes/zerodeck/issues/35)) ([5e18575](https://github.com/ygorsimoes/zerodeck/commit/5e18575e9a5a04be5c7ba6199e300f2c31d96e49))


### 📚 Documentation

* **security:** record assets, trust boundaries and residual risks ([#36](https://github.com/ygorsimoes/zerodeck/issues/36)) ([d288f80](https://github.com/ygorsimoes/zerodeck/commit/d288f80a265698d9fdbb02f88d41dad18219d54b))

## [0.1.1](https://github.com/ygorsimoes/zerodeck/compare/v0.1.0...v0.1.1) (2026-11-28)


### ✨ Features

* **cef:** supervise Steam injection with bounded recovery ([868d3f9](https://github.com/ygorsimoes/zerodeck/commit/868d3f9a849f27a158fa44ef20e77297f3c04e00))
* **cef:** supervise Steam injection with bounded recovery ([64663b2](https://github.com/ygorsimoes/zerodeck/commit/64663b23f71e77567b18d291959e4bd1cfc5bfbb))
* **foundation:** ZeroDeck Rust monorepo, Python plugin host, TS 7 frontend & Docker setup ([#1](https://github.com/ygorsimoes/zerodeck/issues/1)) ([ccfa3c9](https://github.com/ygorsimoes/zerodeck/commit/ccfa3c93d80b58744d6f5b48788481e018b1d149))
* **frontend:** add plugin diagnostics and the API v2 file picker ([2e56bc6](https://github.com/ygorsimoes/zerodeck/commit/2e56bc64d6828b354bdcaf2b0674104a3879b6ab))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([f7a89ca](https://github.com/ygorsimoes/zerodeck/commit/f7a89ca9411509d79372e34f039ea61cf0b23102))
* **frontend:** load Decky plugin bundles through a clean-room ABI ([5fbdf25](https://github.com/ygorsimoes/zerodeck/commit/5fbdf250a72c8e8613b57361155076728f48bcc0))
* **plugin-host:** implement Phase 2 supervisor, privilege isolation, and Python parity ([#16](https://github.com/ygorsimoes/zerodeck/issues/16)) ([83eaa77](https://github.com/ygorsimoes/zerodeck/commit/83eaa7705e43d7a669b378bf029e7c1f664da731))
* **plugins:** enforce privileged launches and qualify Stable releases ([#24](https://github.com/ygorsimoes/zerodeck/issues/24)) ([940d6be](https://github.com/ygorsimoes/zerodeck/commit/940d6beed050cfce422c6965a6f210015a168d6e))
* **plugins:** support verified administrator-controlled adoption ([582f23a](https://github.com/ygorsimoes/zerodeck/commit/582f23ae403956705473d9cc2fdfedf1733001c9))
* **qam:** add plugin panel with loader and CEF status ([9c3f4dc](https://github.com/ygorsimoes/zerodeck/commit/9c3f4dc989c0a71660a7f8396354d7f862a332b6))
* **qam:** add plugin panel with loader and CEF status ([40fda16](https://github.com/ygorsimoes/zerodeck/commit/40fda16a8f553287502d101f89134dd6c4c983bf))
* **release:** configure Release Please, GHCR/tarball publishing, PR lint, and OSS docs ([#7](https://github.com/ygorsimoes/zerodeck/issues/7)) ([18d4c01](https://github.com/ygorsimoes/zerodeck/commit/18d4c016244022c7fbfa2eb96a83f0d8fb5bcc63))
* **server,core:** implement Phase 3 full server, FilePicker, and plugin installer ([69e6cd1](https://github.com/ygorsimoes/zerodeck/commit/69e6cd1ac43578eaff85d85ec99d76e31a201c90))
* stabilize release, CI, and Steam integration ([bab59f1](https://github.com/ygorsimoes/zerodeck/commit/bab59f1c7e9cd361f76e9297c98ee79f7672b0eb))
* **updater:** add native update, recovery and CI-signed release channels ([#23](https://github.com/ygorsimoes/zerodeck/issues/23)) ([6737c80](https://github.com/ygorsimoes/zerodeck/commit/6737c808bdb47c253088161549d10ba0031f8cab))


### 🐛 Bug Fixes

* address the whole-branch review ([dbe2253](https://github.com/ygorsimoes/zerodeck/commit/dbe22536a7965bced7933bf6702d1d758f8b4b4d))
* all-or-nothing plugin extraction, WebSocket limits/keepalive/FULL_SYNC, reconnect backoff ([#11](https://github.com/ygorsimoes/zerodeck/issues/11)) ([72cc07f](https://github.com/ygorsimoes/zerodeck/commit/72cc07fdb3b9af08b066bc75c0e630653c4a9d5e))
* block DNS rebinding, redact auth token, harden atomic writes and CI ([#10](https://github.com/ygorsimoes/zerodeck/issues/10)) ([8b5cd49](https://github.com/ygorsimoes/zerodeck/commit/8b5cd49e3a49f0be85b5d90a9430f2de29f11e6d))
* **cef:** bootstrap Steam globals and require confirmed QAM ([7c6b314](https://github.com/ygorsimoes/zerodeck/commit/7c6b3145cd0744b4a640ba96563700799cf3b13f))
* **cef:** recover failed bootstrap attempts in the same page ([3e64dea](https://github.com/ygorsimoes/zerodeck/commit/3e64dea1880dd2e14aad8c905511427c4e067553))
* **ci:** install the smoke fixtures as container root ([45cc108](https://github.com/ygorsimoes/zerodeck/commit/45cc1082ae693d44490a9a5a070f0fe7b8580a0d))
* close out review findings (auth on /ws and /fetch, frontend boot retry, fuzzing, release provenance) ([#14](https://github.com/ygorsimoes/zerodeck/issues/14)) ([8a0efd2](https://github.com/ygorsimoes/zerodeck/commit/8a0efd2a53f8650eb92d3e19b0e516866926066d))
* close the review findings before merging ([52969b2](https://github.com/ygorsimoes/zerodeck/commit/52969b27a2d43077ac419eb2dd0a352a09e7d0a3))
* **frontend:** discard stale plugin loads and evaluate legacy bundles correctly ([6b55c52](https://github.com/ygorsimoes/zerodeck/commit/6b55c5251e6a1b53cbc29864c7e209bcb2708c22))
* **frontend:** reconcile plugin inventory and deduplicate initialization ([f21e157](https://github.com/ygorsimoes/zerodeck/commit/f21e157651d72db44895e5312431f2f6b17c9472))
* **frontend:** reject invalid calls and ignore superseded sockets ([4a2883d](https://github.com/ygorsimoes/zerodeck/commit/4a2883d7c9ed3f9259cfe15f69cd6e003611184f))
* harden plugin discovery, Python worker IPC, WS reconnect, and systemd unit ([#9](https://github.com/ygorsimoes/zerodeck/issues/9)) ([13bd2ea](https://github.com/ygorsimoes/zerodeck/commit/13bd2eaa06843c43fe496c7f1a3259a964a57ecb))
* IPv6/hostname binding and healthcheck, deterministic discovery, daemon e2e tests, CI Python matrix ([#12](https://github.com/ygorsimoes/zerodeck/issues/12)) ([54b592a](https://github.com/ygorsimoes/zerodeck/commit/54b592ae0ec7127f2b9b800962ec37dc5e711b38))
* **py-host:** report exception type and traceback for failed plugin calls ([#13](https://github.com/ygorsimoes/zerodeck/issues/13)) ([e5812c5](https://github.com/ygorsimoes/zerodeck/commit/e5812c5b87bb99ee51f7e5cd4aae23b306a88c54))
* **release:** follow release API order for Testing ([a22bc36](https://github.com/ygorsimoes/zerodeck/commit/a22bc36be8bec89ce116a99ead171e19a69f07e0))
* **release:** synchronize Rust lockfiles on automated version bumps ([0a247c6](https://github.com/ygorsimoes/zerodeck/commit/0a247c6a2e9a8007a6a6a8adb505ef3d438b25be))
* **release:** validate the bootstrap bundle and safe recovery path ([a31e6a8](https://github.com/ygorsimoes/zerodeck/commit/a31e6a88600330cd8b4e7a6281ca986eff2227d0))
* security and robustness hardening ([#18](https://github.com/ygorsimoes/zerodeck/issues/18)) ([bd13577](https://github.com/ygorsimoes/zerodeck/commit/bd1357783f1bec934de5cae8db7de4bf8a59e415))
* **server:** make FULL_SYNC replays at-most-once for mutations ([9fc7ba6](https://github.com/ygorsimoes/zerodeck/commit/9fc7ba60e8e9f140a7e6fdcb598acaf96bfb3135))
* **server:** make FULL_SYNC replays at-most-once for mutations ([b72e9f6](https://github.com/ygorsimoes/zerodeck/commit/b72e9f6a40f6ccc76a1d7652f636c40908785404))


### ⚡ Performance Improvements

* **ci:** reduce redundant setup and report validation timings ([25f80c9](https://github.com/ygorsimoes/zerodeck/commit/25f80c90eb98d8c2c7fc670b0359e03e4cdea856))
* measure a worker workload outside the empty-plugin baseline ([18ea58e](https://github.com/ygorsimoes/zerodeck/commit/18ea58eeb6ed1d09f9e199cf189050d7e5929add))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([35821e2](https://github.com/ygorsimoes/zerodeck/commit/35821e26e7ff3b229c9fda01be93352afb81e9f5))
* **release:** budget startup, soak CEF and split Testing from Deck Stable ([d7b5aca](https://github.com/ygorsimoes/zerodeck/commit/d7b5aca46601ab9994714d7b2321393eada3c704))
* stop blocking the async runtime ([#19](https://github.com/ygorsimoes/zerodeck/issues/19)) ([cd768dc](https://github.com/ygorsimoes/zerodeck/commit/cd768dc60bd1543188cf370eb58ac9fe302cd4f0))


### 📚 Documentation

* add ZeroDeck foundation design spec and implementation plan ([2c8fafc](https://github.com/ygorsimoes/zerodeck/commit/2c8fafcbae19b8b6f0b9c103d30dc6f67cc0ad13))
* record the stabilization outcome and the runtime check ([05dfcec](https://github.com/ygorsimoes/zerodeck/commit/05dfceca7a5bf349058ac50e48c59b05eff7b8d8))
* reflect the completed Phase 4 implementation surface ([e36196a](https://github.com/ygorsimoes/zerodeck/commit/e36196a90bb174ac79eb29ad357f61940c786a0e))
* **release:** make on-device validation optional ([8574b0d](https://github.com/ygorsimoes/zerodeck/commit/8574b0df88f9c88e28e7e3636fdc5db63a91c1a4))
* **update:** gate Steam Deck Stable on hardware qualification ([1005f8d](https://github.com/ygorsimoes/zerodeck/commit/1005f8d85d133382cc3dd7899f3d7d8d9db8e337))
