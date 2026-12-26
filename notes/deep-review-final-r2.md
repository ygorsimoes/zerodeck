# ZeroDeck · Blood — re-review de fechamento (r2, PR #127)

- **Head auditado:** `e30eef5` (`fix(blood): port deep-review fix C onto the daemon plugin runtime (B)`)
- **Base:** `refactor/zerodeck-blood` (comparado contra `notes/deep-review-final.md`, head `04c0fcd`)
- **Commits revisados desde `04c0fcd`:** `715883b` (deep-fix A), `040868d` (deep-fix B), `0a15270`/`e30eef5` (deep-fix C portada)
- **Escopo:** re-auditoria hostil dos 23 achados originais + verificação completa (check, native, VM, grafo, versão, licenças, `test-check-graph.py`, `std.crypto`, `*.rs`). Nenhum arquivo de código, teste, CI ou doc foi alterado além desta nota.

## Veredito

**NO-GO (para merge como substituto direto em produção do `main` Rust).**

A evolução desde `04c0fcd` é muito expressiva: **12/23** achados estão integralmente corrigidos, **9/23** estão parciais e apenas **2/23** não foram tocados. Todos os checks automatizados passam (`blood check`, **676/676** testes nativos, **364/364** testes VM com 0 falhas e 312 recusados por host effects, `check-graph` 43 pacotes, `check-version` 0.1.7, `check-license` 5 deps, `test-check-graph.py` 6/6, zero `std.crypto` em código, zero `*.rs`).

Ainda assim, sob o critério original de paridade de produção com o `main` Rust, restam **1 blocker** e **2 high**:

- **Blocker (#3 parcial):** os subsistemas do daemon (plugin manager, admin, CEF), o gate de `release-pipeline.yml:prepare` e o aviso honesto no `README.md` foram resolvidos, **mas** os 7 jobs de release/preview/channels/qualification seguem desligados com `if: false` (`TODO(#17)`/`TODO(13b)`) e a instalação online (`curl | bash`) segue rejeitada.
- **High (#1 parcial):** `dns_native` (`getaddrinfo`) + `SystemResolver` + HTTPS estão ativos em `controller`, `release` e `daemon /fetch`, **mas** o novo `apps/daemon/plugin_runtime.blood:667` (deep-fix B) fixa `provide { gateway_fetch.LiteralResolver }`, quebrando `loader/install_plugin` / `utilities/install_plugin` remoto para qualquer hostname DNS.
- **High (#2 parcial):** `is_forbidden_path_in_root` e `parse_in_root` corrigiram `apps/recover` e `host_fs` (`install.blood`, `journal_io.blood`), **mas** `packages/lifecycle/journal_fs/journal_fs.blood:277,322`, `packages/lifecycle/host/install_recovery.blood:45` e `packages/lifecycle/host_fs/journal_io.blood:46` ainda usam o fallback sem raiz (que mantém o bypass por segmento `data`/`settings`).

> **Nota de escopo:** se o PR for avaliado como **marco de migração de runtime** (aceitando formalmente o escopo parcial `TODO(#17)` já documentado no `README.md`), ele está a apenas 2 correções cirúrgicas (`plugin_runtime.blood:667` + últimos callers sem raiz de #2) de virar **GO com correções**.

## Contagem restante no head `e30eef5`

| Métrica | `04c0fcd` | `e30eef5` |
|---|---:|---:|
| **blocker** | 3 | **1** |
| **high** | 5 | **2** |
| **medium** | 9 | **6** |
| **low** | 6 | **2** |
| **Total aberto** | **23** | **11** (9 parciais + 2 não corrigidos) |

*(Por status dos 23 achados originais: **12 corrigidos**, **9 parciais**, **2 não corrigidos**.)*

## Status dos 23 achados

| # | Severidade original | Status hoje | Evidência (`arquivo:linha`) | Nota |
|---:|---|---|---|---|
| 1 | blocker | **parcial** | `packages/platform/dns_native/dns_native.c:56-144`; `dns_native.blood:1-143`; `packages/runtime/gateway_fetch/resolver.blood:65-75`; `apps/controller/network.blood:216-240`; `apps/controller/main.blood:932`; `apps/release/http_api.blood:178-187`; `apps/release/main.blood:623`; `apps/daemon/main.blood:715`; **`apps/daemon/plugin_runtime.blood:667`**; `apps/installer/main.blood:733` | `dns_native` + `SystemResolver` + HTTPS ativos e testados (`dns_native_tests.blood:4,31,51,58`, `network_tests.blood:689-696,782-881`, `http_tests.blood:688-745`, `vertical_slice_tests.blood:1301`). **Resta (high):** `apps/daemon/plugin_runtime.blood:667` (novo no deep-fix B) força `LiteralResolver` no install remoto de plugins (`ws_routes.blood:235` não propaga `HostResolver`). `apps/installer/main.blood:733` também mantém `LiteralResolver` (online install desligado). Comentários/strings residuais `TODO(tls_native)` em `fetch_client.blood:68,88` e comentário desatualizado em `gateway.blood:108`. |
| 2 | blocker | **parcial** | `packages/lifecycle/recover_reader/recover_reader.blood:132-147`; `packages/lifecycle/backup/manifest.blood:270-285`; `packages/lifecycle/journal/journal.blood:158-173`; `packages/lifecycle/host/path_and_hash.blood:285-287`; `apps/recover/recover.blood:95,710`; `packages/lifecycle/host_fs/install.blood:100`; `packages/lifecycle/host_fs/journal_io.blood:46,103,411`; **`packages/lifecycle/journal_fs/journal_fs.blood:277,322`**; **`packages/lifecycle/host/install_recovery.blood:45`**; `packages/lifecycle/host/installed_files.blood:68,100`; `packages/lifecycle/backup/decision.blood:179` | `is_forbidden_path_in_root` / `parse_in_root` corrigiram `recover` e `host_fs` (`recover_reader_tests.blood:311-337`, `manifest_tests.blood:350-357`, `host_tests.blood:457-461`, `recover_tests.blood:601`). **Resta (high):** `journal_fs.blood:277,322` ainda chama `journal.parse(...)`, `host/install_recovery.blood:45` ainda chama `is_forbidden_host_path(p)` mesmo tendo `root`, e `host_fs/journal_io.blood:46` (`validate_root`) usa o fallback sem raiz (`installed_files.blood:68,100` e `backup/decision.blood:179` idem). |
| 3 | blocker | **parcial** | `.github/workflows/channels.yml:50`; `preview.yml:51`; `qualify-release.yml:95`; `release.yml:47`; `release-pipeline.yml:47,158,508`; `apps/installer/main.blood:447-453`; `deploy/update/install.sh:140-170`; `README.md:43-65`; `apps/daemon/main.blood:475,492,594`; `apps/daemon/ws_routes.blood:274-305,391-445`; `apps/daemon/plugin_runtime.blood`; `apps/daemon/admin_runtime.blood`; `apps/daemon/cef_runtime.blood` | Daemon plugin manager, admin e CEF agora estão ligados e testados (`apps/daemon/wiring_tests.blood:505,635,820,932,1061`); `release-pipeline.yml:prepare` foi gateado (`if: ${{ false }}`) e `README.md` avisa explicitamente do escopo parcial. **Resta (blocker de paridade):** 7 jobs de release/preview/channels/qualification seguem `if: false` (`TODO(#17)`/`TODO(13b)`) e `install.sh` online segue rejeitado. |
| 4 | high | **corrigido** | `apps/recover/recover.blood:199-225,329-354` | `apply_dir_mode` abre com `.ReadNonBlockNoFollow`, valida `stat_fd` (`st.kind == .Dir`) e só então chama `fchmod` (`apply_file_mode`). Testado em `apps/recover/recover_tests.blood:661`. |
| 5 | high | **corrigido** | `packages/platform/storage/safe_open.c:80-102`; `safe_open.blood:24-25,58-60,133`; `apps/installer/host_install.blood:32-52,156`; `apps/installer/host_state.blood:175` | `zc_storage_statvfs` calcula `f_bavail * f_frsize` real (com checagem de overflow); `FREE_SPACE_FACT_BYTES` foi removido. Testado em `safe_path_tests.blood:304` e `installer_tests.blood:991`. |
| 6 | high | **parcial** | `apps/daemon/assets.blood:135-167,189-401,573`; `apps/daemon/worker.blood:88-100,310`; **`apps/daemon/main.blood:575,614`** | Segurança corrigida: `read_jailed_manifest_text` usa `SafePath` (`O_NOFOLLOW`) com teto de 64 KiB (`daemon_tests.blood:404`). `PluginDirCache` / `FsGatewayAssetsCached` existem e são testados (`daemon_tests.blood:432`), **mas** `apps/daemon/main.blood:575,614` ainda instancia `FsGatewayAssets` (sem cache), mantendo scan de diretório por asset GET (**medium**). |
| 7 | high | **corrigido** | `tools/check-graph.sh:557-566,639-646,731-744,870-951,954-1035` | Todas as 4 brechas fechadas: `dep_caps` checado antes do `continue` de `test_only`, `extract_extern_symbols` vs `ffi.symbols` e varredura de `.c` em disco, `TEST_CAP_CEILING` e auditoria de `workspace.blood` (`members`/`grants`). Coberto por `python3 tools/test-check-graph.py` (`6/6`). |
| 8 | high | **corrigido** | `apps/controller/operations_backup.blood:96-146,368,419` | `ops_pax_path_record` e `ops_tar_headers` emitem cabeçalho estendido PAX `x` (`path=`) quando `name.len() > 100`. Testado em `operations_tests.blood:2022` (> 100 e > 255 bytes). |
| 9 | medium | **corrigido** | `packages/platform/processes/spawn.c:386-425` | `signal_group_or_pid` envia sinal ao grupo `-pid` (com fallback para `pid` em `ESRCH`) tanto no sinal inicial quanto em `SIGKILL`. Testado em `spawn_tests.blood:356`. |
| 10 | medium | **corrigido** | `packages/platform/processes/spawn.c:158-159` | `zc_spawn` valida `path[path_len - 1] == 0` e `cwd[cwd_len - 1] == 0` antes do `fork` (sem teste negativo dedicado). |
| 11 | medium | **corrigido** | `packages/platform/tls_native/tls_native.c:273-284,709` | `free_conn` restaura `conn->orig_flags` via `restore_flags(conn->fd, conn->orig_flags)` tanto em erro quanto em `zc_tls_close` (sem teste dedicado de `F_GETFL`). |
| 12 | medium | **parcial** | `apps/installer/host_readiness.blood:27,72-73`; `apps/controller/operations_activate.blood:74,122-123`; `apps/daemon/worker.blood:403-406,698,738`; `apps/controller/network.blood:285,324,348` | Deadlines principais usam `std.sys.Clock.now()` com subtração protegida contra salto negativo. Residual **low**: `network.blood:285` e `worker.blood:698` ainda usam soma `now + timeout` sem saturação explícita (`admin_runtime.blood:40,49` usa `wall_ns` para timestamps de epoch, o que é esperado). |
| 13 | medium | **parcial** | `packages/lifecycle/host_fs/journal_io.blood:264-370`; **`apps/recover/recover.blood:485-565`** | Corrigido em `host_fs/journal_io.blood` (`std.Map<str, u32>` sem `.clone()`). **Não corrigido em `apps/recover/recover.blood:485-565`**: ainda usa `Vec<SavedEntryMode>`, busca linear `lookup_saved_mode` e `modes.clone()` a cada nível recursivo. |
| 14 | medium | **parcial** | `packages/lifecycle/host_fs/journal_io.blood:264-303`; **`apps/recover/recover.blood:485-512`** | Corrigido em `host_fs/journal_io.blood` (falha fechado com `JournalInvalid` e rejeita duplicatas; `host_fs_tests.blood:363`). **Não corrigido em `apps/recover/recover.blood:485-512`**: ainda faz `continue` silencioso em itens malformados e aceita duplicatas. |
| 15 | medium | **parcial** | `apps/daemon/worker.blood:640-646`; **`apps/daemon/main.blood:497-500`** | Fronteira de spawn corrigida (`worker.blood:640-646` recusa spawn se `current_euid()` retornar `.None`). Residual **medium/baixo**: `apps/daemon/main.blood:497-500` ainda assume `is_root = false` quando `current_euid()` é `.None` (pula resolução de `host_uid`/`host_gid`, embora `worker.blood` ainda bloqueie). |
| 16 | medium | **parcial** | `apps/controller/operations_restore.blood:280-292`; **`apps/controller/operations_backup.blood:161-168`** | Variáveis mortas sombreadas removidas de `operations_restore.blood`. **Não corrigido:** `ops_backup_safe_mode` continua alargando `0o000` para `0o644` (arquivo) / `0o755` (diretório). |
| 17 | medium | **não corrigido** | `apps/recover/recover.blood:71-80`; `apps/controller/operations_backup.blood:395-397` | `normalized_abs` ainda aceita `//`, `/./` e `/` final; `operations_backup.blood:395-397` ainda reporta qualquer `err.kind is .Other { .. }` como `"refusing to archive the symlink"` sem checar `ELOOP`. |
| 18 | low | **corrigido** | `deploy/update/install.sh:230-236` | `--start` adicionado uma única vez no ramo `else`. |
| 19 | low | **corrigido** | `packages/platform/storage/safe_open.c:104-106` | Comentário explícito documenta que `zc_storage_umask` é global de processo, não thread-safe e restrito a testes sequenciais. |
| 20 | low | **corrigido** | `apps/daemon/worker.blood:385` | Probe Python redireciona `stdout` para `os.devnull` e limita `stderr` com `_Cap` (últimos 512 B do traceback). Testado em `daemon_tests.blood:335`. |
| 21 | low | **corrigido** | `AGENTS.md:42`; `CONTRIBUTING.md:121,171,206`; `README.md:41-65`; `docs/migration/blood-idioms.md:191-193` | Pins `pnpm@12.29.0`, gates `TODO(#17)` de `just dist`/online `install.sh` e contagens (`43` `package.blood`, `78` `*_tests.blood`, `676` testes nativos) alinhados. |
| 22 | low | **corrigido** | `packages/lifecycle/trust_crypto/trust_crypto.blood:183-214` | `parse_private_key` rastreia `in_block`/`saw_end` e rejeita texto não vazio antes de `BEGIN` ou depois de `END`. Testado em `trust_crypto_tests.blood:363-384`. |
| 23 | low | **não corrigido** | `tools/check-graph.sh:503-521`; arquivos > 500 linhas (`45` no total) | *(Correção ao review anterior: em `ALLOWED_DEPS`, `gateway_http` → `gateway_fetch` já é unidirecional.)* Porém há **45** arquivos não-teste > 500 linhas (antes 42): deep-fix B adicionou `apps/daemon/plugin_runtime.blood` (1.452 linhas) e `apps/daemon/admin_runtime.blood` (1.172 linhas). |

## Ainda abertos — Blockers e High

1. **[blocker] #3 (parcial) — Entrega/release ainda desligados (`TODO(#17)`/`TODO(13b)`) e `install.sh` online rejeitado**
   - Onde: `.github/workflows/{channels.yml:50,preview.yml:51,qualify-release.yml:95,release.yml:47,release-pipeline.yml:47,158,508}`, `apps/installer/main.blood:447-453`, `deploy/update/install.sh:140-170`.
   - O que falta: subcomandos GitHub API/signing/qualify/dist em `apps/release` e `apps/signer` e instalador online (ou decisão explícita de manter o merge com escopo parcial documentado).

2. **[high] #1 (parcial) — Install remoto de plugins via WS fixa `LiteralResolver`**
   - Onde: `apps/daemon/plugin_runtime.blood:667` (`ws_routes.blood:235` não declara `gateway_fetch.HostResolver` em `needs`).
   - O que falta: propagar `gateway_fetch.HostResolver` de `apps/daemon/main.blood:715` (onde `SystemResolver` já está provido) até `plugin_runtime.blood`, removendo o `provide { gateway_fetch.LiteralResolver }` interno. (Opcional enquanto online install estiver desligado: trocar `LiteralResolver` em `apps/installer/main.blood:733`.)

3. **[high] #2 (parcial) — Callers remanescentes do fallback sem raiz de `is_forbidden_path`**
   - Onde: `packages/lifecycle/journal_fs/journal_fs.blood:277,322`, `packages/lifecycle/host/install_recovery.blood:45`, `packages/lifecycle/host_fs/journal_io.blood:46`, `packages/lifecycle/host/installed_files.blood:68,100`, `packages/lifecycle/backup/decision.blood:179`.
   - O que falta: migrar `journal_fs` para `journal.parse_in_root(..., root)`, `host/install_recovery.blood:45` para `is_forbidden_host_path_in_root(p, root)` e `host_fs/journal_io.blood:46` para a forma ancorada; adicionar testes cobrindo root sob `data/` ou `settings/` nesses adapters.

## Medium e Low remanescentes

| # | Severidade hoje | Onde | Pendência |
|---:|---|---|---|
| 6 | medium | `apps/daemon/main.blood:575,614` | Trocar `FsGatewayAssets` por `FsGatewayAssetsCached(PluginDirCache, ...)` (já implementado e testado em `assets.blood`). |
| 13 | medium | `apps/recover/recover.blood:485-565` | Migrar `read_tree_modes`/`copy_tree_durable` de `Vec` + linear scan + `modes.clone()` para `std.Map<str, u32>` por empréstimo (como já feito em `host_fs/journal_io.blood`). |
| 14 | medium | `apps/recover/recover.blood:485-512` | Falhar fechado em entradas malformadas/duplicadas de `.modes` (como já feito em `host_fs/journal_io.blood`). |
| 15 | medium | `apps/daemon/main.blood:497-500` | Tratar `current_euid() == .None` de forma fail-closed ou logar explicitamente antes do spawn (onde `worker.blood:640-646` já bloqueia). |
| 16 | medium | `apps/controller/operations_backup.blood:161-168` | Preservar `0o000` em `ops_backup_safe_mode` (ou documentar a política de normalização). |
| 17 | medium | `apps/recover/recover.blood:71-80`; `apps/controller/operations_backup.blood:395-397` | Rejeitar `//`, `/./` e `/` final em `normalized_abs`; checar `ELOOP` antes de emitir mensagem de symlink em `.Other`. |
| 12 | low | `apps/controller/network.blood:285`; `apps/daemon/worker.blood:698` | Usar aritmética saturada em `now + timeout` (os bugs de subtração e `host_readiness`/`operations_activate` já foram corrigidos). |
| 23 | low | 45 arquivos não-teste > 500 linhas | Fatiar especialmente `plugin_runtime.blood` (1.452), `fetch_client.blood` (1.275), `status.blood` (1.240), `admin_runtime.blood` (1.172) e `admin_ops.blood` (1.134). |

## Verificação executada no head `e30eef5`

```text
blood check                                -> ok: check (exit 0)
BLOOD_OFFLINE=1 blood test --engine native -> ok listed=0 picked=676 executed=676 passed=676 failed=0 skipped=0 refused=0 (exit 0)
BLOOD_OFFLINE=1 blood test --engine vm     -> listed=0 picked=676 executed=364 passed=364 failed=0 skipped=0 refused=312 (exit 0)
./tools/check-graph.sh                     -> check-graph: ok (43 pacotes) (exit 0)
./tools/check-version.sh                   -> check-version: ok (0.1.7) (exit 0)
./tools/check-license.sh                   -> check-license: ok (5 dependencias travadas, licencas e origens verificadas) (exit 0)
python3 tools/test-check-graph.py          -> test-check-graph: ok (6/6) (exit 0)
grep -rn 'std\.crypto' packages apps       -> 0 ocorrências em código (16 em comentários)
find . -name '*.rs' -not -path './.git/*'  -> 0
```
