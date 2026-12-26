# Resposta à review externa — wave 3 (PR #127)

- **Data:** 2026-12-25
- **Review:** `REQUEST CHANGES` sobre `refactor/zerodeck-blood` @ `45aee7e` (achados 1.1, 1.2,
  1.3, 2.1–2.10 e linhas da tabela §3).
- **Fechamento:** `refactor/zerodeck-blood` @ `2c7e734` (fixes S, W, L, R, G, D1, D2 e D3
  integrados; esta resposta e a recalibração documental vêm nos commits seguintes).
- **Validação:** cinco notas independentes, todas em Docker
  (`zerodeck-blood-dev:0.0.22-verify`, `--user 0:0`):
  [`validation-w3-security.md`](validation-w3-security.md),
  [`validation-w3-worker.md`](validation-w3-worker.md),
  [`validation-w3-lifecycle.md`](validation-w3-lifecycle.md),
  [`validation-w3-gateway.md`](validation-w3-gateway.md) e
  [`validation-w3-reactor-dist.md`](validation-w3-reactor-dist.md).
- **Resultado da triagem:** **20 achados CONFIRMADOS** (com correção e teste de regressão) e
  **1 REFUTADO** (limite HTTP de 1 MiB no `/fetch`, já coberto pelo `RoutePolicy` de 16 MiB).

## Matriz principal (itens §1 e §2 da review)

| Achado | Veredito da validação | Commit(s) do fix | Teste(s) de regressão (nome exato) |
| --- | --- | --- | --- |
| **1.1** Plugin `root` sem preflight no spawn | **CONFIRMADO** (P0) | `c912914` | `W3-1.1 root plugin spawn must refuse non-root-owned writable tree and py_modules`; `W3-1.1 spawn_plugin_worker must refuse root_flag combined with has_native_backend`; `W3-1.1 pure preflight and ownership checks exist and refuse unsafe root plugin trees` |
| **1.2** TOCTOU no instalador privilegiado | **CONFIRMADO** (P0) | `143e356` | `W3-1.2 run_host must verify sha256 before extracting untrusted manual archive`; `W3-1.2 run_host must not extract swapped managed archive after sha256_file` |
| **1.3** Pipeline de distribuição desligado (7 jobs + cascata; instalação online rejeitada) | **CONFIRMADO** (P0) | D1: `c3df7d6`, `f196996`; D2: `53e2b63`, `8d9f3fc`, `0a06e4f`, `a3b2dbb`; D3: `143e8fe`, `5d690d0`, `2c7e734` | Ver a seção **Detalhamento W3-1.3** abaixo |
| **2.1** Eventos `decky.emit()` (`type: 2`) descartados | **CONFIRMADO** (P1) | `31711ee` | `W3-2.1 decky.emit type 2 events reach WebSocket clients as loader/plugin_event` |
| **2.2** `/cef/status`, `/cef/bootstrap` e `/cef/reset` sempre 503 | **CONFIRMADO** (P1) | `bd4861c` | `CEF HTTP endpoints return live supervisor status and JSON instead of 503`; `cef HTTP routes return live supervisor status, reset and bootstrap responses` |
| **2.3** Backend nativo nunca executado | **CONFIRMADO** (P1) | `31711ee` | `W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py` |
| **2.4** Atualização mantém worker antigo | **CONFIRMADO** (P1) | `f5015ca` | `W3-2.4 reconciliation restarts worker when catalog revision changes in same directory`; domínio puro: `W3-2.4 plugin_descriptor_changed detects revision, version, entrypoint, api_version, and flags changes` |
| **2.5** Confirmação antes de readiness | **CONFIRMADO** (P1) | `f5015ca` | `W3-2.5 failed upgrade backend startup rolls back to previous plugin tree`; `W3-2.5 failed confirmation journal write rolls back candidate and restores previous tree` |
| **2.6** Chamadas sem deadline real | **CONFIRMADO** (P1, com nuance de replay) | `f5015ca` | `W3-2.6 in-flight plugin call times out and releases pending execution resources after 60s`; `W3-2.6 route timeouts separate 60s RPC from 30m install and expire disconnected calls`; `W3-2.6 per-plugin concurrent call cap queues 17th call and enforces IPC line limit` |
| **2.7** Operações bloqueantes no reactor | **CONFIRMADO** (P1) | `47a8324`, `be222b0`, `e40332d`, `19c7e43` (integração/porte `f42dd8e`) | `W3-2.7: slow /fetch upstream headers block GatewayServer.step and starve /healthz`; `W3-2.7: admin_apply_json blocks calling thread with Clock.sleep(20ms) x 50`; extra R5: `GatewayServer Date header uses wall-clock time instead of monotonic uptime` |
| **2.8** Limites de IPC, memória e concorrência ausentes no worker | **CONFIRMADO** (P1) | `31711ee` | `W3-2.8 unterminated >4MiB worker stream is bounded and kills the worker`; `W3-2.8 complete IPC line larger than 4MiB is rejected instead of parsed as a reply`; `W3-2.8 enqueue_call refuses a single IPC call line larger than 4MiB`; `W3-2.8 enqueue_call bounds queued caller IPC bytes to 8MiB per plugin` |
| **2.9** Auto-recovery incompleto | **CONFIRMADO** (P1) | `f5015ca` | `W3-2.9 dead worker triggers automatic reconciliation without catalog mutation`; `W3-2.9 repeated worker crashes trip backoff or crash-loop circuit breaker`; domínio puro: `W3-2.9 crash backoff escalates, resets after stability window, and trips breaker after 5 crashes` |
| **2.10** TOCTOU no SHA-256 de plugin | **CONFIRMADO** (P1 local; P2 remoto herdado) | `c912914` | `W3-2.10 install_plugin_managed must not install swapped archive after sha256 verification` |

## Matriz da tabela §3 da review

| Item da §3 | Veredito da validação | Commit do fix | Teste(s) de regressão (nome exato) |
| --- | --- | --- | --- |
| RPC HTTP legado (`POST /methods/call_plugin_method`) sempre 503 | **CONFIRMADO** (P1) | `bd4861c` | `legacy HTTP call_plugin_method reaches the live plugin worker like WS does`; `legacy methods route forwards call_plugin_method to an active backend` |
| `remote_binary` só reconhecido/contado no manifesto | **CONFIRMADO** (P1) | `31711ee` | `W3-3 remote_binary package.json entry is downloaded to bin/ with 0755 and verified bytes` |
| `zerodeckctl bootstrap`, `unquarantine` e `adopt-plugin` ausentes | **CONFIRMADO** (P1) | `29a8592` | `unquarantine CLI removes a reviewed digest from update state`; `bootstrap CLI checks a verified generation and parses its documented flags`; `adopt-plugin CLI publishes a verified local archive into the root plugin store` |
| Limite HTTP de 1 MiB do reactor vs. 16 MiB do `/fetch` | **REFUTADO** (sem defeito no estado atual) | Nenhum (comportamento já correto; testes adicionados em `50cf650`) | `fetch route accepts a 2 MiB request body (route cap 16 MiB overrides reactor 1 MiB default)`; `fetch route still rejects 16 MiB + 1 before reading the body` |
| `update_status` carregado só no startup | **CONFIRMADO** (P2) | `62ced23` | `update_status reflects a controller snapshot written after daemon startup` |
| stdout/stderr de plugins drenados e descartados | **CONFIRMADO** (P2) | `31711ee` | `W3-3.x raw plugin stdout/stderr lines are logged instead of drained and discarded` |
| Watcher de hot reload debug não conectado | **CONFIRMADO** (P2) | `62ced23` | `debug plugin hot reload is watched and emits reload events` |
| Shutdown encerra com chamadas WS pendentes e para workers em sequência | **CONFIRMADO** (P2) | `e40332d` (integração/porte `f42dd8e`) | `W3-3.x: daemon SIGTERM drops detached WS call still pending in coord.pending`; `W3-3.x: stop_all_workers stops stubborn workers sequentially (N * 2000ms)` |

## Detalhamento W3-1.3 (reativação da distribuição)

A validação confirmou 7 jobs desligados em 5 workflows (`preview.yml`, `qualify-release.yml`,
`release.yml`, `release-pipeline.yml` e `channels.yml`), 4 jobs adicionais bloqueados em cascata,
19 subcomandos ausentes em `apps/release` e o modo online rejeitado em
`deploy/update/install.sh` e `apps/installer`. A distribuição foi reativada em três blocos:

- **D1 — empacotamento, publicação, planejamento/corte, pós-condições e aliases**
  (`c3df7d6`, `f196996`; testes em `apps/release/release_d1_tests.blood`):
  `D1 docs-links valid fixture ignores code comments caches and absolute URLs`,
  `D1 body renders sorted asset table, fallback and trims trailing whitespace`,
  `D1 assets table structure and mutation detection`,
  `D1 package extracts a local tar fixture with docker and emits valid archives`,
  `D1 promote-image-aliases builds exact docker buildx imagetools argv`,
  `D1 immutable-releases client parses enabled flag`,
  `D1 plan computes stable and beta releases over the loopback GitHub API`,
  `D1 cut creates tag-only commit, draft and pipeline dispatch over loopback API`,
  `D1 verify postconditions prepare and release with signed remote channel`,
  `D1 publish validates profile and source-sha before network`.
  Reativou `release.yml:cut`, `release-pipeline.yml:prepare` e `aliases`.
- **D2 — provenance, qualificação, canais assinados e previews**
  (`53e2b63`, `8d9f3fc`, `0a06e4f`, `a3b2dbb`; testes em
  `apps/release/release_d2_tests.blood` e `apps/installer/qualification_tests.blood`):
  `D2 qualification builds and verifies a v2 predicate from exact bytes and rejects tampering`,
  `D2 lifecycle result parsing validates suite profile and scenarios`,
  `D2 provenance verify-build and verify-qualification consume synthetic attestation fixtures`,
  `D2 sign-channel writes signed channel and install manifest verified locally and remotely`,
  `D2 update-channels reconciles immutable releases with authenticated monotonic sequence`,
  `D2 preview prepare and verify builds schema 1/2 descriptors and rejects tampering and expiry`,
  `D2 preview index and revocation are signed monotonic and reject replay tamper and expiry`,
  `D2 preview publish uploads immutable release assets and writes the signed index last`;
  `qualification packaged lifecycle scenarios consume candidate archives` (só executa quando
  `ZERODECK_LIFECYCLE_MANUAL`/`MANAGED` e os SHA-256 esperados estão definidos; é a prova do
  harness empacotado, com `just test-qualification` e `just qualify-release`). Reativou
  `release-pipeline.yml:build/qualify/publish/channels/verify`, `qualify-release.yml:qualify`,
  `channels.yml:sign` e `preview.yml:publish`.
- **D3 — instalação online** (`143e8fe`, `5d690d0`, `2c7e734`; testes em
  `apps/installer/online_tests.blood`, `deploy/update/tests/install-local-e2e.sh` e
  `deploy/update/tests/entrypoints.sh`):
  `online signed channel checks positive and negative cases over injected DNS loopback`,
  `online download streams bounded bytes and rejects hash or size divergence`,
  `online install installs signed channel through host and persists monotonic sequence`,
  `online install rejects archive digest mismatch before host mutation`,
  `online exact release descriptor verifies and plans`,
  `online preview rejects revoked preview index entries`,
  `online download rejects an untrusted TLS certificate`,
  `online preview verifies signed index and descriptor`.
  `deploy/update/install.sh` passou a encaminhar o modo online/canal/preview e o modo local
  verificado, e `install-local-e2e.sh` entrou em `_release-scripts` (`5d690d0`).

## Vereditos negativos e limites da validação

- **Limite HTTP do `/fetch` (REFUTADO):** o `/fetch` registra
  `RoutePolicy { max_body: 16 MiB }` em `packages/runtime/gateway_http/route_table.blood`, que
  sobrescreve o default de 1 MiB do reactor. O teste com POST real de 2 MiB chega ao handler e
  16 MiB + 1 retorna 413 antes de ler o corpo. Os dois testes continuam verdes.
- **Factory coverage dos testes:** os testes de gateway/CEF/status/watcher/shutdown sobem o
  `zerodeckd` real com clientes loopback; os testes de segurança/worker/lifecycle exercitam o
  spawn real de worker e o instalador de plugins; os testes de release e instalação online usam
  servidores loopback e fixtures sintéticas (sem rede real, credenciais ou chaves de produção).
  Onde só há decisão de domínio puro, a matriz de compatibilidade registra isso explicitamente.

## O que ficou fora e por quê

1. **Testes diferenciais Rust×Blood.** A validação comparou o comportamento com `origin/main`
   via `git show` e reproduziu cada sintoma no Blood, mas não há execução automatizada
   Rust×Blood lado a lado. Os crates, `Cargo.toml`/`Cargo.lock` e `fuzz/*.rs` foram removidos no
   bloco 15; um diferencial contínuo exigiria reintroduzir a árvore e o toolchain Rust, fora do
   escopo do PR #127.
2. **Medição de RSS, CPU e latência do runtime Blood no Steam Deck.** Os números de performance
   em `README.md` e [`performance-budget.md`](../docs/architecture/performance-budget.md) são o
   baseline pré-migração medido em macOS arm64; não houve nova campanha de RSS/CPU/latência do
   `zerodeckd` Blood em hardware Deck, nem verificação das metas de release nesse hardware.
   Os itens não bloqueantes conhecidos continuam em
   [`perf-review.md`](../docs/migration/perf-review.md).
3. **Validação em Steam Deck físico / Gaming Mode / cliente Steam real.** Nenhuma execução em
   dispositivo físico foi feita nesta wave; o adaptador QAM nativo e o cliente ESM nativo seguem
   aguardando verificação física e a matriz mantém `Partial`/`Not yet` para essas linhas.
4. **Refactor arquitetural de split do `apps/daemon`.** A sugestão de dividir o daemon em
   submódulos/unidades menores não foi aplicada: a wave 3 manteve as correções localizadas nos
   arquivos existentes (`main.blood`, `worker.blood`, `plugin_runtime.blood`, `plugin_reconcile.blood`
   etc.) para não misturar refactor estrutural com os fixes da review. Um fatiamento sem mudança
   de comportamento fica para PR próprio; o inventário de arquivos extensos está no
   [`chip-review-2026-12-25.md`](chip-review-2026-12-25.md) (item 16).
5. **Rede real, GitHub real e chaves de assinatura reais.** Os testes de release, canais e
   instalação online usam mocks loopback e chaves efêmeras de teste (como o próprio harness
   exige); a execução ponta a ponta contra GitHub/artefatos publicados ocorre nos workflows
   reativados (D1–D3), não na verificação local.

## Verificação do fechamento

Executada em Docker (`zerodeck-blood-dev:0.0.22-verify`, `--user 0:0`, cache Blood montado em
`/root/.cache/blood`), com `BLOOD_TEST_TIMEOUT_MS=60000` para evitar o timeout ambiental de 30 s
dos testes `controller.backup` sob carga:

```text
blood check                         -> ok: check
blood test --engine native          -> ok listed=0 picked=750 executed=750 passed=750 failed=0 skipped=0 refused=0
blood test --engine vm              -> ok listed=0 picked=750 executed=372 passed=372 failed=0 skipped=0 refused=378
./tools/check-graph.sh              -> check-graph: ok (43 pacotes)
./tools/check-version.sh            -> check-version: ok (0.1.7)
./tools/check-license.sh            -> check-license: ok (5 dependencias travadas, licencas e origens verificadas)
```
