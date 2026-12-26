# ZeroDeck · Blood — chip review final (PR #127)

- **Data:** 2026-12-25
- **Base auditada:** `f5d2039` (`chore(ci): re-run the Blood verification after the deep-review fixes`) sobre `refactor/zerodeck-blood`
- **Referência Rust:** `/root/zd-analysis/zerodeck/crates/*` (`origin/main`)
- **Toolchain / imagem:** Blood `0.0.22` (`zerodeck-blood-dev:0.0.22-verify`, `BLOOD_OFFLINE=1`)
- **Escopo:** revisão final de lacunas funcionais vs. Rust, bugs/corridas, fronteiras de segurança/FFI/caps, erros/UX, testes e alinhamento de toda a documentação e links relativos. Nenhum contrato público (wire/IPC/CLI/JSON/TS) foi alterado.

## Veredito

**GO com correções** (para o marco de migração de runtime/core com escopo parcial `TODO(#17)` explicitamente documentado; **não** substitui ainda o trem automatizado de release nem o `install.sh` online).

Todos os achados seguros e internos remanescentes do `notes/deep-review-final-r2.md` e desta varredura foram corrigidos com testes unitários, todas as métricas e links relativos de documentação foram alinhados à árvore real (**0 links quebrados em 72 arquivos `.md`/`.mdx` e 170+ links relativos**), e toda a verificação passou no container: `blood check`, **683/683** testes nativos, **368/368** testes VM (`refused=315` esperados por host effects), `check-graph.sh` (**43** pacotes), `check-version.sh` (`0.1.7`), `check-license.sh` (**5** deps travadas) e `test-check-graph.py` (**6/6**).

## Contagem por severidade e status

| Severidade | Quantidade |
| --- | ---: |
| **blocker** | 1 |
| **high** | 1 |
| **medium** | 6 |
| **low** | 10 |
| **Total** | **18** |

| Status | Quantidade |
| --- | ---: |
| **corrigido** | 10 |
| **proposto** | 4 |
| **aceito** | 4 |
| **Total** | **18** |

## Achados

| # | Severidade | arquivo:linha | Achado | Status (corrigido/proposto/aceito) | Nota |
| --- | --- | --- | --- | --- | --- |
| 1 | blocker | `.github/workflows/{channels,preview,qualify-release,release,release-pipeline}.yml`; `apps/installer/main.blood:447`; `deploy/update/install.sh:140` | 7 jobs de release/preview/channels/qualification seguem desligados com `if: false` (`TODO(#17)`/`TODO(13b)`) e flags online de `install.sh` seguem rejeitadas | proposto | Escopo parcial documentado honestamente em `README.md`, `docs/guides/developer-quickstart.md`, `website/src/pages/download.astro` e `docs/migration/final-report.md`; aguarda subcomandos restantes de `apps/release`. |
| 2 | high | `apps/controller/main.blood:725-867` vs `crates/zerodeck-updater/src/main.rs:254-305` | Subcomandos `bootstrap`, `unquarantine` e `adopt-plugin` existem em Rust `zerodeckctl`, mas não estão despachados em Blood `apps/controller/main.blood` | proposto | Expansão de superfície CLI pública — não alterada aqui; registrada como proposta de paridade futura. |
| 3 | medium | `apps/recover/recover.blood:472-590` | `read_tree_modes`/`copy_tree_durable` usavam `Vec<SavedEntryMode>`, busca linear, `modes.clone()` por diretório e `continue` silencioso em itens malformados/duplicados de `.modes` | corrigido | Migrado para `std.Map<str, u32>` com parse estrito fail-closed (espelhando `packages/lifecycle/host_fs/journal_io.blood`) e teste `read_tree_modes fails closed on malformed, non-object, and duplicate entries` em `apps/recover/recover_tests.blood`. |
| 4 | medium | `apps/recover/recover.blood:71-90` | `normalized_abs` aceitava `//`, `/./` e `/` final | corrigido | Rejeita segmentos vazios internos, `.`, `..` e `/` final (preservando `"/"`) + teste `normalized_abs rejects double slashes, dot segments, and trailing slashes` em `apps/recover/recover_tests.blood`. |
| 5 | medium | `apps/daemon/main.blood:572,614` | Daemon vivo instanciava `FsGatewayAssets` (sem cache), reescaneando `plugins_dir` a cada GET de asset | corrigido | Trocado para `FsGatewayAssetsCached(plugin_cache, ...)` com `plugin_cache.release()` em saída antecipada e shutdown normal. |
| 6 | medium | `apps/daemon/main.blood:495-503` | `is_root` assumia `false` quando `std.os.current_euid()` retornava `.None` | corrigido | Falha fechado antes de alocar `workers` (movido acima de `Vec.new_linear<PluginWorker>()` para satisfazer linearidade). |
| 7 | medium | `apps/controller/operations_backup.blood:161-168` | `ops_backup_safe_mode` alargava arquivos regulares `0o000` para `0o644` | corrigido | Preserva `0o000` em arquivos regulares (mantendo fallback `0o755` em diretórios para preservar travessia no staging) + teste em `apps/controller/operations_tests.blood`. |
| 8 | medium | `apps/controller/operations_backup.blood:395-400` | Qualquer `err.kind is .Other { .. }` era reportado como `"refusing to archive the symlink ${path}"` | corrigido | Verifica `code == std.os.ELOOP` antes da mensagem de symlink; demais erros reportam `err.kind` real. |
| 9 | low | `apps/controller/main.blood:482,495` | `main_help_text()` omitia `dashboard`, `recover`, `admin` e `steam-preflight`; `main_offline_supported` listava `completions` (não despachado em `zerodeckctl`) | corrigido | Help atualizado e ramo morto `completions` removido + asserts adicionados em `apps/controller/main_tests.blood`. |
| 10 | low | `apps/daemon/main.blood:626`; `apps/daemon/worker.blood:698`; `apps/controller/network.blood:285` | Somas `now + timeout` de deadline sem saturação explícita em `u64` | corrigido | Adições saturadas contra `u64.MAX`. |
| 11 | low | `packages/runtime/gateway_fetch/fetch_client.blood:68,88`; `packages/runtime/gateway_http/gateway.blood:108` | Comentários e mensagem residuais `TODO(tls_native)` e `LiteralResolver` | corrigido | Atualizados para refletir `tls_native` e `HostResolver` ambiente. |
| 12 | low | `README.md:42`; `docs/migration/{blood-idioms,ci-status,final-report,layout}.md`; `website/src/pages/download.astro` | Contagens antigas (`42`, `76`, `652`, `676`, `4 .c`, ausência de `dns_native.c`) e ausência de aviso de `TODO(#17)` em `download.astro` | corrigido | Alinhado aos números reais da árvore (`345`/`111,213` em `packages+apps`, `352`/`112,668` com `tools/dto-gen`, `43` manifestos, `78` `*_tests.blood`, `5` shims `.c`, `683` testes nativos, `368` VM passados). |
| 13 | low | `packages/platform/storage/safe_open.c:104` | `zc_storage_umask` usa `umask()`, global de processo | aceito | Restrito e documentado apenas para testes unitários sequenciais. |
| 14 | low | `packages/lifecycle/{activation,admin}` (`TODO(verify)`) | `pkg/verify` não está embutido no cache offline da imagem dev | aceito | Testes de invariantes rodam nas suítes nativa/VM sem rede. |
| 15 | low | `apps/release/archive.blood:12` (`TODO(13b/13c)`) | Extração de imagem Docker / `node --check` pendente | proposto | Acompanha o fechamento dos subcomandos de `apps/release` (`TODO(#17)`). |
| 16 | low | 45 arquivos `.blood` não-teste > 500 linhas (`plugin_runtime.blood` 1.451; `fetch_client.blood` 1.275; `status.blood` 1.240; `admin_runtime.blood` 1.172; `admin_ops.blood` 1.134) | Arquivos extensos dificultam revisão | proposto | Fatiamento futuro em PR dedicado de refatoração sem mudança de comportamento. |
| 17 | low | Suítes `*_tests.blood` (`cases=8` em property tests e `Clock.sleep` em harnesses loopback) | Property tests nativos rodam 8 casos por padrão; fixtures HTTP/TLS usam sleeps curtos de polling (5–40 ms) | aceito | Fuzzing profundo roda via `blood test --fuzz` no workflow nightly; não há sleeps fixos de startup no caminho crítico. |
| 18 | low | `apps/installer/main.blood:733` | Mantém `LiteralResolver` no installer | aceito | Install online segue rejeitado (`TODO(#17)`); migrar para `SystemResolver` quando habilitado. |

## Já resolvidos antes deste review (`5a23499`, `7e1226c`)

Conferidos no código em `f5d2039` (não reabertos):
- `apps/daemon/plugin_runtime.blood` agora propaga `gateway_fetch.HostResolver` (`SystemResolver`) em vez de fixar `LiteralResolver`.
- `packages/lifecycle/journal_fs/journal_fs.blood`, `packages/lifecycle/host/install_recovery.blood` e `packages/lifecycle/host_fs/journal_io.blood` usam checagens ancoradas na raiz (`parse_in_root` / `is_forbidden_host_path_in_root`).
- `.github/workflows/release-pipeline.yml:prepare` usa gate estático `if: false` aceito pelo `zizmor`.
- `packages/platform/processes/spawn_tests.blood` determinístico no teste de kill de grupo de processo.

## Auditoria de segurança e fronteiras

- **Shims C (exatos 5):** `packages/lifecycle/trust_crypto/sodium_ed25519.c`, `packages/platform/dns_native/dns_native.c`, `packages/platform/processes/spawn.c`, `packages/platform/storage/safe_open.c`, `packages/platform/tls_native/tls_native.c`.
- **Criptografia:** `0` ocorrências de `std.crypto` em código (`packages/` e `apps/`).
- **Resquícios Rust:** `0` arquivos `.rs` no repositório.
- **Comparação de token e CORS:** `tokens_match` (`packages/runtime/gateway_http/auth.blood:43-54`) é constant-time por XOR acumulado; CORS restrito a `https://steamloopback.host`.
- **Links relativos:** validados em todos os `.md`/`.mdx` do repositório (`0` quebrados).
- **Métricas reais da árvore:**
  - `packages/` + `apps/`: **345** arquivos `.blood`, **111.213** linhas
  - `packages/` + `apps/` + `tools/dto-gen`: **352** arquivos `.blood`, **112.668** linhas
  - Manifestos `package.blood`: **43** (`35` em `packages/`, `7` em `apps/`, `1` em `tools/dto-gen`)
  - Arquivos de teste `*_tests.blood`: **78**
  - Testes: **683** nativos (`683/683` ok), **368** executados em VM (`368/368` ok, `315` recusados por host effects)

## Docs alterados

- `README.md` — atualizado `652+` → `683` testes nativos.
- `docs/migration/blood-idioms.md` — atualizado `676` → `683` testes nativos.
- `docs/migration/ci-status.md` — atualizados manifestos (`43`), contagens por pacote (adicionado `dns_native`, total `683`) e resultado VM (`368/368`, `315` recusados).
- `docs/migration/final-report.md` — atualizadas métricas (`345`/`111.213`, `352`/`112.668`, `43` manifestos, `78` arquivos de teste, `5` shims `.c`, `683` testes), fechamento de `TODO(tls_native)` e referência a este relatório.
- `docs/migration/layout.md` — atualizados árvore (`dns_native/`), contagens por pacote (`683`), shims C (`5`) e lista de TODOs abertos.
- `website/src/pages/download.astro` — adicionada nota clara sobre gating `TODO(#17)` de `install.sh` online / releases automatizados.
- `notes/chip-review-2026-12-25.md` — este relatório.

## Verificação executada (`zerodeck-blood-dev:0.0.22-verify`)

```text
blood check                                -> ok: check (exit 0)
BLOOD_OFFLINE=1 blood test --engine native -> ok listed=0 picked=683 executed=683 passed=683 failed=0 skipped=0 refused=0 (exit 0)
BLOOD_OFFLINE=1 blood test --engine vm     -> listed=0 picked=683 executed=368 passed=368 failed=0 skipped=0 refused=315 (exit 0)
./tools/check-graph.sh                     -> check-graph: ok (43 pacotes) (exit 0)
./tools/check-version.sh                   -> check-version: ok (0.1.7) (exit 0)
./tools/check-license.sh                   -> check-license: ok (5 dependencias travadas, licencas e origens verificadas) (exit 0)
python3 tools/test-check-graph.py          -> test-check-graph: ok (6/6) (exit 0)
```

## `git diff --stat` consolidado (antes do commit)

```text
 README.md                                         |  2 +-
 apps/controller/main.blood                        |  4 +-
 apps/controller/main_tests.blood                  |  4 ++
 apps/controller/network.blood                     |  6 +-
 apps/controller/operations_backup.blood           |  7 ++-
 apps/controller/operations_tests.blood            |  8 +++
 apps/daemon/main.blood                            | 19 +++++--
 apps/daemon/worker.blood                          |  7 ++-
 apps/recover/recover.blood                        | 67 ++++++++++++++---------
 apps/recover/recover_tests.blood                  | 42 ++++++++++++++
 docs/migration/blood-idioms.md                    |  2 +-
 docs/migration/ci-status.md                       | 46 ++++++++--------
 docs/migration/final-report.md                    | 48 ++++++++--------
 docs/migration/layout.md                          | 46 ++++++++--------
 packages/runtime/gateway_fetch/fetch_client.blood |  5 +-
 packages/runtime/gateway_http/gateway.blood       |  2 +-
 website/src/pages/download.astro                  |  5 ++
 17 files changed, 205 insertions(+), 115 deletions(-)
```
