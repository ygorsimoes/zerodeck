# Validação independente — wave 3, reactor/concorrência e distribuição (W3-2.7, W3-3.x, W3-1.3)

- **Data:** 2026-12-25
- **Base auditada:** `refactor/zerodeck-blood` @ `45aee7e` (branch de worktree `ygorsimoes/zd-w3-reactor`)
- **Referência Rust antiga:** `origin/main` (`git show origin/main:<path>`)
- **Ambiente:** `docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood -w /workspace zerodeck-blood-dev:0.0.22-verify` (Blood `0.0.22`, `BLOOD_OFFLINE=1`)
- **Escopo:** validação independente **sem** alterar código de produção nem workflows. Apenas testes de regressão em arquivo novo e este relatório foram adicionados.

## Resumo dos vereditos

| Achado | Severidade | Veredito | Evidência principal |
| --- | --- | --- | --- |
| **W3-2.7** — Operações bloqueantes no reactor principal | P1 | **CONFIRMADO** | `/healthz` bloqueado por **741 ms** durante espera de cabeçalhos `/fetch` (`800 ms`); `admin_apply_json` dorme sincronamente **1042 ms**; DNS (`getaddrinfo`), TLS handshake, CDP (`5 s` x `depth <= 4`), download/extração de plugin, `spawn`/`stop` de worker e I/O de disco rodam todos no loop único. |
| **W3-3.x** — Shutdown encerra com chamadas WS pendentes e parada sequencial | P2 | **CONFIRMADO** | Daemon real encerrou com `exit_code=0` e fechou o WS (`eof_after_ms=10`) com chamada IPC ativa em `slow-echo`, porque `!keep_http` torna o guard `coord.pending.len() == 0u64` código morto. `stop_all_workers` com 2 workers teimosos levou **4007 ms** (sequencial `N * 2000 ms`, ultrapassa `TimeoutStopSec=15` com 8 workers). |
| **W3-1.3** — Pipeline de distribuição desativado | P0 (alegado) | **CONFIRMADO** | Exatos **7 jobs com `if: false`** em 5 workflows + **4 jobs downstream** bloqueados em cascata em `release-pipeline.yml`; instalação online rejeitada em `deploy/update/install.sh:134-140` e `apps/installer/main.blood:447-453`. |

---

## 1. W3-2.7 — Operações bloqueantes no reactor principal (P1) — **CONFIRMADO**

### Localização (`file:line`)

1. **Loop único sequencial (`apps/daemon/main.blood:619-676`):** executa `server.step()`, `step_cef()`, `ws_loop.step_at()`, `process_ws_message()`, `poll_workers()`, `reconcile_plugin_workers()` e `persist_settings_if_dirty()` na mesma thread, sem worker pool nem isolamento.
2. **`/fetch` bloqueia em DNS, connect, TLS handshake e espera de cabeçalhos (`packages/runtime/gateway_http/server.blood:353-409,765-767`; `packages/runtime/gateway_fetch/fetch_client.blood:1093-1177`):**
   - O streaming não bloqueante do corpo só começa **após** `open_upstream_pinned` retornar e `fetch_queue.push(...)` ocorrer (`server.blood:401-409`).
   - Dentro de `server.step()` → `handle_fetch_stream` → `open_fetch_upstream` → `open_upstream_pinned`:
     - DNS síncrono via `HostResolver.resolve` → `getaddrinfo()` bloqueante (`packages/platform/dns_native/dns_native.c:98`).
     - TCP `connect` com `DEFAULT_CONNECT_TIMEOUT_MS = 10_000 ms` (`fetch_client.blood:20,478`).
     - Handshake TLS síncrono via `tls_native.TlsClient.connect_fd_with_ca` (`fetch_client.blood:1016-1025`).
     - Espera de cabeçalhos HTTP com `DEFAULT_HEADER_TIMEOUT_MS = 30_000 ms` (`fetch_client.blood:21,1132,1152-1164`), repetida em até `max_redirects = 5` hops no mesmo turno.
3. **Subprocessos administrativos e polling com `Clock.sleep` (`apps/daemon/admin_runtime.blood:757-775,831-890,951-1035,1036-1055`):**
   - `admin_run_controller` executa `std.sys.Process.run_status(cmd)` sincronamente em `admin_check_json`, `admin_plan_json`, `admin_apply_json` (`verify`) e `admin_cancel_json`.
   - `admin_apply_json` ainda executa `systemctl start --no-block` e depois dorme `50 × 20 ms = ~1000 ms` (`std.sys.Clock.sleep(std.time.millis(20i64))`, linha `1030`) dentro do handler WS.
4. **CEF / CDP síncrono (`apps/daemon/cef_runtime.blood:142-186`; `packages/runtime/cef_cdp/transport.blood:20-21`; `http_client.blood:234-255`):**
   - Embora `HttpGetClient.step` e `WsCdpClient.step` sejam máquinas não bloqueantes, `step_cef()` chama os wrappers síncronos `fetch_tabs` (`http_get_loopback`) e `cdp_evaluate`, cada um com timeout padrão de **5 s**, com recursão de até `depth <= 4` no tick do reactor.
5. **Download e extração de plugins (`apps/daemon/plugin_runtime.blood:669-725,793-805`):**
   - `open_upstream_pinned` + loop síncrono de `upstream.read_chunk()` acumulando o arquivo inteiro em `Vec<u8>` em RAM, seguido de `write_durable_mode` e `extract_archive_to` (com `write_durable_mode` por arquivo extraído), tudo dentro de `process_ws_message()`.
6. **Spawn e stop de workers (`apps/daemon/plugin_reconcile.blood:51-106`; `apps/daemon/worker.blood:7,10,595-750,829-856`):**
   - `spawn_plugin_worker` espera o startup probe em loop síncrono por até `STARTUP_PROBE_TIMEOUT_NS = 10 s` (`worker.blood:10,747`).
   - `PluginWorker.stop()` espera até `WORKER_STOP_TIMEOUT_MS = 2000 ms` (`worker.blood:7,848`).
7. **I/O de disco no loop principal:** `persist_settings_if_dirty` (`main.blood:377`, `write_durable`), `admin_read_text` (`admin_runtime.blood:53-74`), `list_filepicker_for_args` (`filepicker.blood`) e `FsGatewayAssetsCached` (`assets.blood`).

### Testes criados (`apps/daemon/validation_w3_reactor_tests.blood`)

- `daemon.W3-2.7: slow /fetch upstream headers block GatewayServer.step and starve /healthz`
- `daemon.W3-2.7: admin_apply_json blocks calling thread with Clock.sleep(20ms) x 50`

### Saída real (Docker, HEAD `45aee7e`)

```text
daemon.W3-2.7: admin_apply_json blocks calling thread with Clock.sleep(20ms) x 50 (depth 0, Direct) native
  fail cases=1: W3-2.7 admin_apply_json: elapsed_ms=1042 is_err=true
blood failure: assert failed in daemon:daemon.W3-2.7: admin_apply_json blocks calling thread with Clock.sleep(20ms) x 50#3b0b00b555fa (apps/daemon/validation_w3_reactor_tests.blood:203)
1042 >= 200

daemon.W3-2.7: slow /fetch upstream headers block GatewayServer.step and starve /healthz (depth 0, Direct) native
  fail cases=1: W3-2.7 /fetch: status_body=HTTP/1.1 504 Gateway Timeout
Date: Thu, 08 Jan 1970 21:43:34 GMT
Vary: Origin
Content-Type: text/plain; charset=utf-8
Connection: close
Content-Length: 50

upstream request timed out during response headers elapsed_ms=801
W3-2.7 /healthz: elapsed_ms=741 ok=true
blood failure: assert failed in daemon:daemon.W3-2.7: slow /fetch upstream headers block GatewayServer.step and starve /healthz#219f4d0384f1 (apps/daemon/validation_w3_reactor_tests.blood:161)
741 >= 200
```

Leitura: `/healthz` disparado `60 ms` após `/fetch` ficou travado exatamente até o timeout de cabeçalhos (`60 + 741 = 801 ms`). Em produção (`DEFAULT_HEADER_TIMEOUT_MS = 30_000 ms`), um único servidor lento paralisa HTTP, WS, CEF e IPC do daemon por 30 s (ou mais em redirects).

---

## 2. W3-3.x — Shutdown pode terminar antes das chamadas WS pendentes e para workers sequencialmente (P2) — **CONFIRMADO**

### Localização (`file:line`)

1. **Saída imediata ignorando `coord.pending` (`apps/daemon/main.blood:666-673` + `packages/runtime/gateway_http/server.blood:769-771`):**
   ```blood
   // apps/daemon/main.blood:666-673
   if notified_stopping {
       if !keep_http || now_ns >= shutdown_deadline_ns {
           break
       }
       // If no HTTP connections remain and no WS replies are in flight, finish right away.
       if server.is_drained() && coord.pending.len() == 0u64 {
           break
       }
   }
   ```
   Como `GatewayServer.step()` retorna `!s.reactor.is_drained()` quando `is_draining()` é verdadeiro (`server.blood:769-771`), `!keep_http` é `true` assim que não há conexões HTTP no `http.Reactor`. Conexões WS foram desacopladas para `ws_loop`, logo `server.is_drained()` é imediatamente `true` mesmo com `coord.pending.len() > 0`. O `break` na linha `668` dispara no primeiro tick e torna a linha `671` **código morto**. Em seguida, `ws_loop.close()` (linha `680`) fecha o socket abruptamente sem frame Close nem entrega da resposta.
2. **Parada sequencial de workers (`apps/daemon/main.blood:253-256,684`; `apps/daemon/worker.blood:7,848`):**
   ```blood
   priv fn stop_all_workers(move workers: Vec<PluginWorker>) needs { processes.SpawnHost, std.sys.Net } {
       for w in move workers {
           let _ = w.stop()
       }
   }
   ```
   Cada `w.stop()` chama `processes.wait_kill_timeout(pid, SIGTERM, 2000u64)`. Com `N` workers que ignoram `SIGTERM`, o tempo total é `N × 2 s` sem deadline compartilhado; com 8 workers (16 s) já estoura `TimeoutStopSec=15` (`deploy/systemd/zerodeck.service:25`).
3. **Comparação com Rust (`origin/main:crates/zerodeckd/src/main.rs:880-965`):** `serve_until_shutdown` usava um único `deadline` compartilhado de 12 s com `state.wait_for_tasks(4s)`, `manager.wait_for_operations(4s)` e `manager.shutdown_all()` dentro do mesmo teto.

### Testes criados (`apps/daemon/validation_w3_reactor_tests.blood`)

- `daemon.W3-3.x: daemon SIGTERM drops detached WS call still pending in coord.pending`
- `daemon.W3-3.x: stop_all_workers stops stubborn workers sequentially (N * 2000ms)`

### Saída real (Docker, HEAD `45aee7e`)

```text
daemon.W3-3.x: daemon SIGTERM drops detached WS call still pending in coord.pending (depth 0, Direct) native
  fail cases=1: zerodeckd starting version=0.1.7 plugins_dir=/var/tmp/.zc-w3-shutdown.blood-tmp-19-15359910940473602761/plugins discovered=1 python_host_ready=true
zerodeckd worker ready plugin=slow-echo pid=32
zerodeckd listening on http://127.0.0.1:43387
zerodeckd shutting down (draining up to 12s)
zerodeckd stopped
W3-3.x pending WS shutdown: exit_code=0 outcome=FAIL eof_after_ms=10
blood failure: assert failed in daemon:daemon.W3-3.x: daemon SIGTERM drops detached WS call still pending in coord.pending#1785195a99fa (apps/daemon/validation_w3_reactor_tests.blood:271)

daemon.W3-3.x: stop_all_workers stops stubborn workers sequentially (N * 2000ms) (depth 0, Direct) native
  fail cases=1: W3-3.x stop_all_workers (2 stubborn workers): elapsed_ms=4007
blood failure: assert failed in daemon:daemon.W3-3.x: stop_all_workers stops stubborn workers sequentially (N * 2000ms)#0ac11d3917c6 (apps/daemon/validation_w3_reactor_tests.blood:334)
4007 >= 2800
listed=0 picked=2 executed=2 passed=0 failed=2 skipped=0 refused=0
```

Leitura: embora o log anuncie `"draining up to 12s"`, o socket WS recebeu EOF puro em **10 ms** com a chamada `slow-echo.slow` em voo (marker já gravado no disco). E 2 workers teimosos levaram **4007 ms** em vez de `< 2800 ms` (orçamento paralelo de 2 s).

---

## 3. W3-1.3 — Pipeline de distribuição desativado (P0 alegado) — **CONFIRMADO**

### Inventário exato dos `if: false` (`grep -rn "if: false" .github/`)

```text
.github/workflows/preview.yml:51:    if: false
.github/workflows/qualify-release.yml:95:    if: false
.github/workflows/release.yml:47:    if: false
.github/workflows/release-pipeline.yml:47:    if: false
.github/workflows/release-pipeline.yml:158:    if: false
.github/workflows/release-pipeline.yml:508:    if: false
.github/workflows/channels.yml:50:    if: false
```

(0 ocorrências de `if: ${{ false }}` nos workflows atuais.)

### Efeito cascata nos demais jobs de `release-pipeline.yml`

Além dos **7 jobs** diretamente desligados, outros **4 jobs** em `.github/workflows/release-pipeline.yml` ficam bloqueados/inoperantes por dependerem de `prepare`, `build` e `aliases`:

- `qualify` (linha `345`, `needs: [prepare, build]`) — nunca roda.
- `publish` (linha `370`, `needs: [prepare, build, qualify]`) — nunca roda.
- `channels` (linha `439`, `needs: [prepare, publish]`, `if: always() && needs.publish.result == 'success'`) — nunca roda.
- `verify` (linha `547`, `needs: [prepare, build, qualify, publish, channels, aliases]`, `if: always()`) — falharia por `RELEASE_ID` vazio (além de chamar `verify` com flags incompatíveis).

### O que cada job chamaria hoje e como falha

| # | Arquivo:linha | Job | Receitas / comandos chamados | Estado atual (`justfile` / `apps/release`) | Falha esperada hoje |
| --- | --- | --- | --- | --- | --- |
| 1 | `.github/workflows/channels.yml:50` | `sign` | `just update-channels`; `just release verify-channel` (local e `--remote`) | `justfile:438-459` sai com `exit 1` (`TODO(13b)`); subcomando `verify-channel` ausente em `apps/release/main.blood` | `error: TODO(13b): zerodeck-release update-channels is not yet ported` e `unknown command: verify-channel` |
| 2 | `.github/workflows/preview.yml:51` | `publish` | `just preview-prepare`; `just preview-publish` | `justfile:255-301` sai com `exit 1` (`TODO(13b)`) | `error: TODO(13b): zerodeck-release preview-prepare is not yet ported` |
| 3 | `.github/workflows/qualify-release.yml:95` | `qualify` | `just release provenance verify-build`; `just test-qualification`; `just qualify-release` | `provenance` e `qualify` ausentes em `apps/release/main.blood`; `justfile:313-321` e `722-745` saem com `exit 1` (`TODO(13b)`) | `unknown command: provenance`, `packaged lifecycle qualification harness is not yet ported`, `zerodeck-release qualify is not yet ported` |
| 4 | `.github/workflows/release.yml:47` | `cut` | `just release cut --operation ...` | `cut` ausente em `apps/release/main.blood` | `unknown command: cut` |
| 5 | `.github/workflows/release-pipeline.yml:47` | `prepare` | `just release candidate --verify --channel ... --operation ... --tag ... --release-id ... --source-sha ... --work-dir ... --output ...` | `candidate --verify` **existe** em `apps/release/main.blood:410-460` (`verify_candidate_api`) | Ainda exige validação live contra GitHub API + correção do gate e do `verify` downstream |
| 6 | `.github/workflows/release-pipeline.yml:158` | `build` | `just dist`; `just test-release-package`; `just verify-managed-image`; `just release assets/manifest/body/publish`; `just release provenance verify-build` | `_dist` (`justfile:495-500`) sai com `exit 1`; `body` e `provenance` ausentes; `assets`, `manifest` e `publish` existem (`apps/release/main.blood:378-409,492-529`); `test-release-package` (`deploy/update/tests/release.sh`) e `verify-managed-image` (`justfile:479-493`) existem | `error: TODO(13b): zerodeck-release package (Docker extraction -> dist/) is not yet ported`, `unknown command: body`, `unknown command: provenance` |
| 7 | `.github/workflows/release-pipeline.yml:508` | `aliases` | `just promote-image-aliases` | `_promote-image-aliases` (`justfile:470-475`) sai com `exit 1` (`TODO(13b)`) | `error: TODO(13b): zerodeck-release promote-image-aliases is not yet ported` |

Além dos workflows:
- `deploy/update/install.sh:134-140` rejeita qualquer invocação sem `LOCAL_MODE=1` (`online channel installation is not supported in this build`) e rejeita `--channel`/`--version`/`--pr`/`--beta`/`--full` em modo local.
- `apps/installer/main.blood:447-453` rejeita explicitamente instalação via rede (`PLAN_REJECTED: Network installation is not supported by this build.`).
- `justfile:771-775` (`_docs-links`) também sai com `exit 1` (`TODO(13b)`).

### Quantificação do que falta (vs. `origin/main:crates/zerodeck-release/src/main.rs`)

**Já presentes em `apps/release/main.blood` (10 comandos):** `versions` (`check`/`sync`/`bump`), `archive` (`validate`/`identity`/`mutate`/`pack`), `assets`, `manifest`, `candidate`, `tag`, `publish` (com `--profile`/`--source-sha` descartados — ver seção seguinte), `attest`, `verify` (**contrato divergente!** — verifica assinatura de descriptor em vez de pós-condições), `doctor`.

**Faltando em `apps/release` (15 subcomandos/operações do contrato Rust):**
1. `cut` (usado por `release.yml`)
2. `plan` (dependência de `cut`)
3. `body` (usado por `release-pipeline.yml:build`)
4. `package` / extração de imagem Docker → `dist/` (`archive.blood:12`, usado por `_dist`)
5. `provenance verify-build` (usado por `release-pipeline.yml:build` e `qualify-release.yml`)
6. `provenance verify-qualification`
7. `qualify` (usado por `qualify-release.yml`)
8. `verify-predicate`
9. `verify` (pós-condições de release `--channel/--operation/--tag/--release-id`, hoje colide com o `verify` de descriptor!)
10. `verify-channel` (local e `--remote`, usado por `channels.yml`)
11. `sign-channel`
12. `update-channels` (usado por `channels.yml`)
13. `preview-prepare`, `preview-publish`, `preview-revoke`, `sign-preview-index`, `verify-preview-index` (usados por `preview.yml` — 5 subcomandos de preview)
14. `promote-image-aliases` (usado por `release-pipeline.yml:aliases`)
15. `docs-links` (usado por `just _docs-links`)

*(Nota: contando os 5 subcomandos de preview separadamente, são **19 subcomandos/modos** ausentes em `apps/release`, mais o harness de ciclo de vida empacotado em `justfile:722-745` (`_test-qualification`) e o modo online de `apps/installer` + `deploy/update/install.sh`.)*

**Faltando em `apps/installer` para modo online:**
- Trocar `LiteralResolver` por `dns_native.DnsHost` + `gateway_fetch.SystemResolver` em `apps/installer/main.blood:733`.
- Implementar busca/validação assinada de canal (`channels/<ch>.json` + assinatura Ed25519 contra `trusted-root.json`), resolução de `--version`/`--pr`/`--full`, download verificado de `manual`/`generation` e manifest/assinatura, e persistência de âncora de retorno para preview `--full`.
- Remover o gate de rejeição em `apps/installer/main.blood:447-453` e `deploy/update/install.sh:134-140`.

---

## Riscos que a revisão não viu

1. **Bug real no cabeçalho HTTP `Date:` (ano de 1970)** — `packages/runtime/gateway_http/server.blood:751-756` calcula `s.date_buf` usando `std.sys.Clock.now()` (relógio monotônico / uptime desde boot) em vez de `std.time.wall_ns()`. Evidência direta na saída do teste W3-2.7: `Date: Thu, 08 Jan 1970 21:43:34 GMT`.
2. **Guard de shutdown inalcançável (código morto)** — Em `apps/daemon/main.blood:666-673`, `!keep_http` já é verdadeiro assim que `server.is_drained()` é verdadeiro, tornando a linha `671` (`if server.is_drained() && coord.pending.len() == 0u64`) morta e impedindo drenagem de WS.
3. **Flags `--profile` e `--source-sha` descartadas silenciosamente em `apps/release publish`** — `apps/release/main.blood:513-525` lê ambas com `let _ = optional_arg(...)` e fixa `profile: .None, source_sha: .None` em `PublishOptions`. Qualquer reativação futura de `release-pipeline.yml` perderia essa validação sem erro.
4. **Colisão de nome/contrato no subcomando `zerodeck-release verify`** — `release-pipeline.yml:591` espera `verify --channel --operation --tag --release-id` (pós-condições de release), mas `apps/release/main.blood:543-563` implementou `verify` como verificação de assinatura de descriptor (`--descriptor --signature --keys`).
5. **Recursão síncrona `depth <= 4` em `step_cef()` desperdiçando clientes não bloqueantes existentes** — `packages/runtime/cef_cdp/http_client.blood` e `ws_client.blood` já expõem `.step()` não bloqueante, mas `apps/daemon/cef_runtime.blood:157,174` usa os wrappers síncronos (`5 s` cada, podendo encadear vários timeouts no mesmo tick).
6. **Somas `now_ns + timeout_ns` ainda sem saturação fora dos 3 pontos do chip-review** — Exemplos: `packages/runtime/gateway_fetch/fetch_client.blood:341`, `fetch_proxy.blood:160,206`, `packages/runtime/cef_cdp/http_client.blood:75,241`.
7. **Download de plugin sem streaming para disco** — `apps/daemon/plugin_runtime.blood:695-720` lê todo o ZIP para `content: Vec<u8>` em memória antes de persistir em arquivo temporário, combinando bloqueio de reactor com pico de memória.
8. **Divergência factual em `docs/migration/ci-status.md:20,176-180`** — O doc ainda cita `if: ${{ false }}` (workflows usam `if: false`), aponta linhas antigas `release-pipeline.yml:155,505` (atual: `158,508`) e omite `prepare` (`release-pipeline.yml:47`).
9. **`apps/installer/main.blood:733` mantém `LiteralResolver`** — Impede resolução DNS mesmo depois que o modo online for destravado (já citado como `aceito` no chip-review, mas é bloqueador direto para W3-1.3).
10. **Falta de orçamento compartilhado contra `TimeoutStopSec=15`** — `deploy/systemd/zerodeck.service:25` mata o daemon em `15 s`; com drenagem HTTP de até `12 s` + `stop_all_workers` sequencial (`N × 2 s`), apenas 2 workers teimosos após drenagem (ou 8 sem drenagem) excedem o limite do systemd.

---

## Plano concreto de reativação dos jobs (W3-1.3)

Cada etapa deve vir com teste automatizado offline (loopback / fixture local) antes de remover o `if: false`:

1. **Empacotamento e integridade local (`_dist`, `body`, `just test-release-package`)**
   - Portar extração Docker → `dist/` (`package` em `apps/release`, fechando `TODO(13b/13c)` em `apps/release/archive.blood:12`) e ligar `justfile:495` (`_dist`).
   - Implementar `body` (renderização de notas + tabela de assets).
   - Corrigir `publish` em `apps/release/main.blood:513-525` para validar/encaminhar `--profile` e `--source-sha`.
   - **Pré-requisito de reativação:** `just dist` + `just test-release-package` + `just verify-managed-image` verdes em uma imagem runtime real; teste de mutação de `body` e `assets` em `apps/release`.
2. **Orquestração GitHub API (`plan`, `cut`, `verify` de pós-condições, `promote-image-aliases`)**
   - Separar o atual `verify` (descriptor) em `verify-descriptor` ou subcomando dedicado e implementar `verify` de pós-condições (contrato de `release-pipeline.yml:591`).
   - Implementar `plan`, `cut` (com `git-cliff` baseline) e `promote-image-aliases` (usando `docker buildx imagetools`).
   - **Pré-requisito de reativação:** testes de contrato HTTP com servidor loopback mockando API GitHub (inclusive `immutable-releases` e PATCH reenviando `tag_name`) antes de reativar `release.yml:cut`, `release-pipeline.yml:prepare/build/aliases`.
3. **Provenance e qualificação (`provenance verify-build`, `qualify`, `_test-qualification`)**
   - Implementar `provenance verify-build` / `verify-qualification`, `qualify`, `verify-predicate` em `apps/release`.
   - Portar o harness empacotado de ciclo de vida (`justfile:722-745`, `_test-qualification`) para Blood consumindo apenas os archives candidatos.
   - **Pré-requisito de reativação:** execução verde de `just test-qualification` + `just qualify-release` em runner `linux/x86_64` com archives sintéticos/reais antes de reativar `qualify-release.yml:qualify`.
4. **Canais assinados e previews (`sign-channel`, `update-channels`, `verify-channel`, 5 comandos `preview-*`)**
   - Reaproveitar `apps/signer` / `trust_crypto` (mantendo chave montada read-only fora do workspace).
   - Implementar `sign-channel`, `update-channels`, `verify-channel` (local + `--remote`) e os 5 comandos de preview (`preview-prepare`, `preview-publish`, `preview-revoke`, `sign-preview-index`, `verify-preview-index`).
   - **Pré-requisito de reativação:** testes de monotonicidade de `sequence`, revogação e expiração contra `trusted-root.json` antes de reativar `channels.yml:sign` e `preview.yml:publish`.
5. **Instalação online (`apps/installer` + `deploy/update/install.sh`)**
   - Substituir `LiteralResolver` por `dns_native.DnsHost` + `gateway_fetch.SystemResolver` (`apps/installer/main.blood:733`).
   - Implementar busca/verificação de canal assinado e download verificado por SHA-256 + Ed25519; reativar flags em `apps/installer/main.blood:447-453` e `deploy/update/install.sh:134-140`.
   - **Pré-requisito de reativação:** teste E2E local com servidor HTTP/HTTPS loopback servindo canal assinado, archives e verificação de recusa em assinatura inválida/downgrade.
6. **Docs links (`_docs-links`)**
   - Implementar subcomando `docs-links check` em `apps/release` e ligar `justfile:771-775`.

---

## Reprodução dos testes criados

Arquivo adicionado: `apps/daemon/validation_w3_reactor_tests.blood` (nenhum arquivo de produção modificado).

```bash
docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood -w /workspace \
  zerodeck-blood-dev:0.0.22-verify sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; BLOOD_OFFLINE=1 blood test --engine native -k "W3-" --show-output apps/daemon'
```

Resultado: **4/4 testes falharam conforme esperado antes da correção**, confirmando W3-2.7 e W3-3.x.
