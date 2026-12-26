# Resposta à Deep Review v2 — wave 4 (PR #127)

- **Data:** 2026-12-26
- **Review:** `REQUEST CHANGES` sobre `refactor/zerodeck-blood` @ `71a3562` (achados P0-01–P0-03,
  P1-01–P1-12, os 8 itens da tabela §5 e "testes silenciosamente ignorados").
- **Fechamento:** `refactor/zerodeck-blood` @ `4db64e6` (4 blocos de fix + 3 ports integrados:
  S/FS, RX, FR, LC; ports `0dd30dc`, `c7bfbac` e `c340dad`; fix P0-02 `8741877`, merge `4db64e6`).
- **Validação:** quatro notas independentes, todas em Docker
  (`zerodeck-blood-dev:0.0.22-verify`, `--user 0:0`):
  [`validation-w4-security-dist.md`](validation-w4-security-dist.md),
  [`validation-w4-rpc.md`](validation-w4-rpc.md),
  [`validation-w4-lifecycle.md`](validation-w4-lifecycle.md) e
  [`validation-w4-resources.md`](validation-w4-resources.md).
- **Resultado da triagem:** **20/20 achados confirmados** (os itens §5.1/§5.5/§5.6/§5.7 se
  sobrepõem a P1-04/P1-09/P1-05 e aparecem como linhas próprias na matriz; §5.2, §5.3, §5.4 e
  §5.8, mais "testes silenciosamente ignorados", completam os 20). Todos receberam correção e
  teste/script de regressão; nenhum achado foi refutado nesta wave.

## Matriz principal — P0/P1, §5 e testes ignorados

| Achado | Veredito da validação | Commit(s) do fix | Teste(s)/script(s) de regressão (nome exato) |
| --- | --- | --- | --- |
| **P0-01** Instalador online inoperante para usuário comum (sem elevação/confirmação) | **CONFIRMADO** | `e17a6de` | `W4-P0-01 run_install as root without --yes must prompt interactively or not silently cancel`; `W4-P0-01 run_install as non-root without --no-sudo must attempt elevation`; `install without TTY and without --yes fails closed before any mutation`; `deploy/update/tests/install-local-e2e.sh` |
| **P0-02** Preflight não protege toda execução privilegiada do Python (cwd/HOME/`user-site`) | **CONFIRMADO** | `7e8d8e0`, `8741877` (merge `4db64e6`) | Policy final em três classes: `RootSafe` (árvore/ancestrais root-owned, sem symlink, não gravável por grupo/outros) → probe root-only; `OwnerOnly { uid, gid }` (dono não-root único, só o dono grava, sem symlink) → probe e re-check derrubados ao uid/gid dono (`probe_from_root=0`), plugin com flag `root` continua recusado; `Unsafe` (grupo/outros gravam, symlink, owner misto) → recusa fail-closed com exit 126. Testes: `W4-P0-02 probe_python_host_with_timeout must refuse group/other-writable python_host_dir when root`; `W4-P0-02 probe_python_host_with_timeout accepts root-owned 0755 tree and drops for owner-only uid 1001`; `W4-P0-02 root plugin is refused when python_host_dir is owner-only uid 1001`; `W4-P0-02 spawn_plugin_worker must not execute user-site usercustomize from user_home as root`; `deploy/update/tests/security_w4_p0_02_cwd_probe.sh` |
| **P0-03** Preview exige artefato `ci-package` que a CI não produz | **CONFIRMADO** | `3c951c8` | `deploy/update/tests/security_w4_preview_artifact.sh` (contrato de `ci.yml`/`preview.yml`); `lifecycle` job em `.github/workflows/ci.yml` |
| **P1-01** RPC HTTP legado bloqueia todo o reactor | **CONFIRMADO** | `1e49bdb` | `W4 P1-01 legacy HTTP RPC blocks /healthz and WS ping until the plugin responds` |
| **P1-02** Respostas WS perdidas durante RPC HTTP | **CONFIRMADO** | `1e49bdb` | `W4 P1-02 concurrent WS reply is lost while legacy HTTP RPC completes` |
| **P1-03** Timeout libera o coordinator, não o worker | **CONFIRMADO** | `1e49bdb` | `W4 P1-03 worker in_flight_calls stays at 16 after coordinator timeout and rejects the 17th call` |
| **P1-04** Instalação/atualização bloqueia o daemon e baixa para memória | **CONFIRMADO** | `9915812` | `P1-04 slow remote plugin install blocks real daemon /healthz and websocket`; `async local plugin install job completes without blocking the reactor`; `async remote install job streams and stages remote_binary asynchronously` |
| **P1-05** Recuperação automática de workers bloqueante | **CONFIRMADO** | `9915812` | `P1-05 slow worker startup blocks reconciliation of healthy worker and /healthz` |
| **P1-06** TOCTOU do arquivo de plugin (mutação in-place do inode) | **CONFIRMADO** | `9915812` | `P1-06 writable archive mutated between hash and extraction swaps extracted plugin payload` |
| **P1-07** Janelas de perda/ambiguidade transacional | **CONFIRMADO** | `9915812` | `P1-07 startup reconciliation recovers a restored tree beside a stale published journal`; `P1-07 parked previous tree without journal is not orphaned at startup`; `P1-07 recovery converges for each crash point of a replacement journal`; `P1-07 legacy unreferenced parked trees preserve target and multiple backups deterministically`; `P1-07 restore_pending_trees reports failure when parked backup vanished and keeps journal` |
| **P1-08** `DISCARD` produzido e ignorado na atualização de plugins | **CONFIRMADO** (upgrade + disable/uninstall/reload) | `1e49bdb` | `W4 P1-08 plugin upgrade drops the DISCARD frame of a pending call`; `W4 P1-08 disable, uninstall and reload leave pending calls hanging without DISCARD` |
| **P1-09** DNS assíncrono sem controle de ciclo de vida | **CONFIRMADO** | `aba5282`, `0c3de54` | `P1-09 UpstreamOpen.step must enforce a deadline while waiting in Resolve phase`; `P1-09 GatewayServer cancels pending_fetches and caps live DNS jobs past max_conns on client disconnect` |
| **P1-10** Administração assíncrona deixa processos órfãos | **CONFIRMADO** | `ccb2e91` | `P1-10 admin command timeout must terminate the detached child process` |
| **P1-11** Estado de confiança do instalador não é atômico com a instalação | **CONFIRMADO** | `e17a6de` | `W4-P1-11 run_install_online must not leave host updated when trust.json write fails`; `W4-P1-11 run_install_online must not roll back concurrent trust.json sequence floor` |
| **P1-12** Modo local do shell não vincula manifesto assinado aos hashes explícitos | **CONFIRMADO** | `e17a6de` | `deploy/update/tests/security_w4_install_manifest_binding.sh`; `deploy/update/tests/install-local-e2e.sh`; `install.sh local archive entry point delegates to host and rejects online mode` |
| **§5.1** Downloads integralmente em memória (ZIP 128 MiB → ~256 MiB) | **CONFIRMADO** (subsumido em P1-04) | `9915812` | `P1-04 slow remote plugin install blocks real daemon /healthz and websocket`; `async remote install job streams and stages remote_binary asynchronously` |
| **§5.2** Polling HTTP a cada 1 ms com `/fetch` ativo | **CONFIRMADO** | `0c3de54` | `P1-09 GatewayServer cancels pending_fetches and caps live DNS jobs past max_conns on client disconnect` (cobre o cancelamento/cap; não há teste dedicado de cadência do `epoll_wait`) |
| **§5.3** Varredura do filesystem de plugins debug por tick | **CONFIRMADO** | `0a54bfc` | domínio puro: `watcher debounce resets deadline, flushes backend before frontend, and gates idle sweeps`; E2E: `debug plugin hot reload is watched and emits reload events` (sem teste dedicado de cadência do scan no daemon) |
| **§5.4** Buscas lineares no `CallCoordinator` (+ clones integrais) | **CONFIRMADO** | `1e49bdb` | `W4 §5.4 CallCoordinator promotes 240 waiting calls FIFO with indexed O(1) lookup` |
| **§5.5** DNS com thread por resolução | **CONFIRMADO** (subsumido em P1-09) | `aba5282` | `P1-09 UpstreamOpen.step must enforce a deadline while waiting in Resolve phase`; `P1-09 GatewayServer cancels pending_fetches and caps live DNS jobs past max_conns on client disconnect` (resolver fake; contagem real de pthreads foi sonda ad-hoc da validação) |
| **§5.6** Inicialização síncrona de workers | **CONFIRMADO** (subsumido em P1-05) | `9915812` | `P1-05 slow worker startup blocks reconciliation of healthy worker and /healthz`; nuance de boot abaixo |
| **§5.7** Backend nativo com janela fixa de 250 ms bloqueante | **CONFIRMADO** | `9915812` | `W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py` (via wrapper de compatibilidade; sem teste dedicado de medição da janela de 250 ms) |
| **§5.8** Acúmulo de eventos durante RPC HTTP bloqueante | **CONFIRMADO** | `1e49bdb` | `W4-PERF-8 blocking HTTP plugin RPC must not accumulate pending_events without draining` |
| **Testes silenciosamente ignorados** (17 retornos antecipados contados como `passed`) | **CONFIRMADO** | `f37e77c` | `tools/test-harness.py` (usado por `just _blood-test`); os 17 testes agora emitem `BLOOD_TEST_SKIP_V1 <reason>` via `test_skip`/equivalentes locais; `docs/migration/test-inventory.md` §12 |

## O que foi feito por bloco

- **S/FS — segurança e distribuição (`e17a6de`, `7e8d8e0`, `3c951c8`):** elevação via `sudo` com
  helper/keyring copiados para `/run/zerodeck-install.XXXXXX` (0700), re-hash e reexecução;
  prompt `[y/N]` para planos online/locais e falha clara sem TTY/`--yes`; `install.sh` local
  delega a `zerodeck-install install` vinculando manifesto assinado e hashes explícitos; probe
  Python com `-I -s`, `HOME=/`, `cwd=/` e classificação de `python_host_dir` em três classes
  (`RootSafe`/`OwnerOnly`/`Unsafe`) com drop do probe ao dono em `OwnerOnly` (fix `8741877`, merge
  `4db64e6`); worker Python com bootstrap isolado, `HOME=/root` para plugins root e
  `WorkingDirectory=/` na unit; lock `maintenance.lock` e commit transacional de
  `state/trust.json` revalidando o piso monotônico antes do marcador; upload do `ci-package`
  (14 dias) no `docker` e download/qualificação no `lifecycle`.
- **RX — RPC unificado (`1e49bdb`):** admissão HTTP assíncrona via `PendingRpcQueue` (sem
  `Clock.sleep` no reactor), `CallOrigin` explícito para rotear replies/erros/timeouts/discards
  entre WS e HTTP, `CallCoordinator` como única fonte do teto de 16 chamadas (worker mantém apenas
  a contabilidade de wire/backpressure), entrega de `DISCARD` via
  `discard_and_queue_outputs` + `flush_deferred_ws_outputs` em upgrade/disable/uninstall/reload/
  watcher/rollback/reconcile com `promote_waiting`, índices O(1) no coordinator e drenagem de
  `take_events()` no RPC HTTP.
- **FR — recursos do runtime e harness (`aba5282`, `0c3de54`, `ccb2e91`, `0a54bfc`, `f37e77c`):**
  pool fixo de DNS (4 threads, fila 64) com cancelamento cooperativo e deadline em `.Resolve`;
  cancelamento de `/fetch` desconectado, cap em `max_conns` e backoff do poll rápido; grupo de
  processos admin com `pid` retido, término SIGTERM→SIGKILL/reap no timeout e no shutdown
  (`admin_shutdown_jobs`) + `ulimit -f` por stream; watcher debug em passada única periódica
  (`LINUX_SWEEP_INTERVAL_MS`) por plugin; `tools/test-harness.py` reporta skips ambientais.
- **LC — ciclo de vida assíncrono e recuperação (`9915812`):** jobs de instalação com download
  em streaming para arquivo privado `0600` e extração/ativação em passos limitados do reactor;
  `remote_binary` também em streaming; `start_plugin_worker` + `poll_worker_startup` /
  `advance_starting_workers` como máquina de estados não bloqueante; cópia verificada `0600` em
  diretório `0700` antes da extração; rollback convergente (mantém journal se restauração falha,
  converge journal publicado obsoleto ao lado de árvore restaurada, confere limpeza de backup
  confirmado e restaura `.previous-*` legados via `plugins.reconcile_legacy`).

### Incidente de CI e policy final do probe P0-02 (`8741877`, merge `4db64e6`)

A primeira correção do P0-02 (`7e8d8e0`) recusava qualquer `python_host_dir` (ou ancestral) que não
fosse root-owned no probe executado como root. Em CI/dev/Steam Deck o checkout pertence ao usuário
comum enquanto o `zerodeckd` roda como root no container; o probe passou a falhar
(`python_host_ready=false`, exit 126) e os plugins Python deixaram de carregar, derrubando o
pipeline.

O fix `8741877` (merge `4db64e6`) substitui "tudo não-root é recusado" pela classificação em três
classes de `classify_python_host_dir`:

- **`RootSafe`** (árvore e ancestrais root-owned, sem symlink, não graváveis por grupo/outros):
  probe root-only como antes;
- **`OwnerOnly { uid, gid }`** (dono não-root único em toda a árvore/ancestrais, só o dono grava,
  sem symlink): probe e re-check derrubados ao uid/gid dono (`probe_from_root=0`); plugin com flag
  `root` nessa árvore continua recusado;
- **`Unsafe`** (grupo/outros gravam, symlink ou owner misto): recusa fail-closed com exit 126.

Regressões em `apps/daemon/security_w4_tests.blood`: raiz 0755 `RootSafe` pronta; árvore 0755
uid/gid 1001 `OwnerOnly` derrubada e `Ready` (`euid=1001 egid=1001 cwd=/`); 0775, symlink e owner
misto recusados com 126; plugin `root` em árvore 1001 recusado; `usercustomize` de `user_home` não
executado como root. A suíte nativa passou a **778/778** no worktree root-owned e o cenário de CI
com `chown -R 1001:1001` também passa.

## Nuance do boot (registro do bloco LC)

O **start inicial** dos workers agora é **paralelo**: `run_daemon_with_ready` chama
`start_plugin_worker` para todos os plugins e depois avança `advance_starting_workers` até todos
ficarem prontos (ou limite de 12 s) antes de abrir o listener e sinalizar `READY`. Isso elimina a
soma sequencial de até 10 s por plugin (apenas o probe mais lento limita o boot), mas **o daemon
ainda espera a readiness inicial antes de subir o `READY` — o arranque não é 100% assíncrono**.
No runtime, a reconciliação é não bloqueante: `reconcile_plugin_workers_at` apenas registra
workers em `starting` e o reactor avança o estado nos ticks seguintes. `spawn_plugin_worker`
permanece como wrapper bloqueante de compatibilidade para chamadores diretos e testes legados.

## O que ficou fora e por quê

1. **Itens da §5 que são observações de medição, não defeitos fechados com benchmark próprio.**
   Os fixes de RX/LC/FR reduzem as causas medidas na revisão — DNS pool/deadline e backoff de
   `/fetch` (`aba5282`, `0c3de54`), passada periódica única do watcher (`0a54bfc`), índices O(1)
   do coordinator (`1e49bdb`), streaming/cópia privada e estado assíncrono de workers
   (`9915812`) — mas não houve nova campanha de RSS/CPU/latência em hardware Deck nem benchmark
   antes/depois do runtime Blood. Além disso, §5.2 (cadência do polling), §5.3 (cadência do scan
   no daemon), §5.5 (contagem real de pthreads) e §5.7 (medição da janela nativa de 250 ms) não
   ganharam teste dedicado de medição; a evidência é o teste comportamental indicado na matriz
   (ou, no caso de §5.5, uma sonda ad-hoc da validação). Ainda restam, registrados nas
   validações: o `ws_wait_ns` de 1 ms no laço principal quando há WS/chamadas pendentes, o
   `lstat` de `update-status` por tick e deadlines administrativos de 10 s por estágio; são
   alvos de medição/ajuste futuro, não regressões reabertas nesta wave.
2. **Validação física em Steam Deck / Gaming Mode / cliente Steam real.** Nenhuma execução em
   dispositivo físico foi feita; o adaptador QAM nativo e o ESM nativo continuam aguardando
   verificação física e a matriz mantém `Partial`/`Not yet` para essas linhas.
3. **Testes diferenciais Rust×Blood.** A validação comparou com `origin/main` via `git show` e
   reproduziu cada sintoma no Blood, mas não há suíte automatizada lado a lado; a árvore e o
   toolchain Rust foram removidos no bloco 15, fora do escopo do PR #127.
4. **Refactor arquitetural do `apps/daemon`** (split em `runtime/plugins/cef/admin/gateway/replay`).
   **Não foi feito e não deve ser dado como feito.** As correções da wave 4 mantiveram-se
   localizadas nos arquivos existentes (`main.blood`, `worker.blood`, `plugin_runtime.blood`,
   `plugin_reconcile.blood`, `admin_runtime.blood`, `gateway_backend.blood`, etc.), o que fez
   `plugin_runtime.blood` crescer ainda mais. Um fatiamento sem mudança de comportamento continua
   pendente para PR próprio.
5. **Rede real, GitHub real e chaves de produção.** Os testes de release/canais/preview e o
   `security_w4_preview_artifact.sh` verificam contratos e mocks loopback/fixtures sintéticas; o
   run real dos workflows `ci.yml`/`preview.yml`/`qualify-release.yml` não é executado na
   verificação local.

## Verificação do fechamento

Executada em Docker (`zerodeck-blood-dev:0.0.22-verify`, `--user 0:0`, cache Blood em
`/root/.cache/blood`), com `BLOOD_TEST_TIMEOUT_MS=60000` (declarado):

```text
blood check                         -> ok: check
blood test --engine native          -> ok listed=0 picked=778 executed=778 passed=778 failed=0 skipped=0 refused=0
./tools/check-graph.sh              -> check-graph: ok (43 pacotes)
./tools/check-version.sh            -> check-version: ok (0.1.7)
./tools/check-license.sh            -> check-license: ok (5 dependencias travadas, licencas e origens verificadas)
python3 tools/test-check-graph.py   -> test-check-graph: ok (6/6)
```
