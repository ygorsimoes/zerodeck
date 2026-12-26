# Validação independente — wave 4, execução unificada de RPC (P1-01, P1-02, P1-03, P1-08)

- **Data:** 2026-12-26
- **Base:** `refactor/zerodeck-blood`, head `71a3562` (PR #127), worktree `zd-w4-rpc-b`.
  Referência Rust antiga: `origin/main` (`git show origin/main:<path>`).
- **Ambiente:** tudo executado em Docker com a imagem `zerodeck-blood-dev:0.0.22-verify`,
  usuário `0:0`, cache Blood em `/root/.cache/blood` e temporários dos testes em `/var/tmp`.
  Nenhum arquivo de produção foi alterado.
- **Escopo:** validação independente + testes de regressão novos em
  `apps/daemon/rpc_w4_validation_tests.blood`. Os testes novos afirmam o contrato e ficam
  vermelhos no código atual; os testes existentes do daemon continuam verdes.

## Resumo executivo

| Sub-achado | Veredito | Evidência principal |
|---|---|---|
| **P1-01** RPC HTTP legado bloqueia todo o reactor | **CONFIRMADO** | `gateway_backend.blood:218-260` roda um loop `Clock.sleep(1ms)` dentro de `GatewayServer.step()`; daemon real: `/healthz` levou **1996,8 ms** e ping WS **1994,9 ms** durante chamada HTTP de 2 s |
| **P1-02** respostas WS perdidas durante RPC HTTP | **CONFIRMADO** | `gateway_backend.blood:112-120,229-255` chama `complete_ipc()` e descarta tudo que não tem `token_raw == 0`; daemon real perdeu a resposta WS nos cenários `ws_first` e `both`, só funcionou em `http_first` |
| **P1-03** timeout libera coordinator, não o worker | **CONFIRMADO** | `worker.blood:1674-1677,1712-1714` só decrementa `in_flight_calls` em resposta IPC; 16 chamadas expiradas no coordinator, worker vivo com `in_flight=16` recusou a 17ª com `WorkerStopped` |
| **P1-08** `DISCARD` produzido e ignorado no upgrade | **CONFIRMADO** | `plugin_runtime.blood:1132-1139` faz `let _ = coord.discard_plugin_calls(...)`; cliente WS com chamada pendente não recebeu frame `type:2` após upgrade bem-sucedido; o mesmo vale (pior) para disable/uninstall/reload, que nem chamam `discard_plugin_calls` |

Comparação com `origin/main`: os quatro achados são **regressões da reescrita Blood** em relação
ao comportamento assíncrono do Rust (`axum`/`tokio`), não lacunas pré-existentes de contrato.

## Base, testes criados e resultado agregado

Novo arquivo: `apps/daemon/rpc_w4_validation_tests.blood`.

Testes criados:

1. `W4 P1-01 legacy HTTP RPC blocks /healthz and WS ping until the plugin responds`
2. `W4 P1-02 concurrent WS reply is lost while legacy HTTP RPC completes`
3. `W4 P1-03 worker in_flight_calls stays at 16 after coordinator timeout and rejects the 17th call`
4. `W4 P1-08 plugin upgrade drops the DISCARD frame of a pending call`
5. `W4 P1-08 disable, uninstall and reload leave pending calls hanging without DISCARD`

Os testes 1, 2, 4 e 5 sobem o `run_daemon_with_ready` real e usam um processo filho Python que
espera o `READY` herdado, abre HTTP/WS reais, exercita plugins Python reais e envia `SIGTERM` ao
pai. O teste 3 usa worker Python real (`spawn_plugin_worker`) e os caminhos de produção
`CallCoordinator.handle_call_with`, `dispatch_invoke_plugin`, `expire_pending_calls` e
`complete_ipc`, com relógio sintético para não esperar os 60 s.

Saída real (daemon, todos os testes novos vermelhos; 68 existentes verdes):

```text
$ docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood check && \
   BLOOD_OFFLINE=1 blood test --engine native apps/daemon 2>&1 | tail -5'
ok: check
...
listed=0 picked=73 executed=73 passed=68 failed=5 skipped=0 refused=0
```

Saída real (suíte completa; 5 falhas novas + 2 timeouts pré-existentes de `apps/controller`
documentados na wave 3, ex. `controller.backup and restore roundtrip over 10000 entries`):

```text
$ docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood check && \
   BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -5'
ok: check
...
listed=0 picked=755 executed=755 passed=748 failed=7 skipped=0 refused=0
```

`./tools/check-graph.sh` → `check-graph: ok (43 pacotes)`; `./tools/check-version.sh` →
`check-version: ok (0.1.7)`.

---

## P1-01 — RPC HTTP legado bloqueia todo o reactor

**Veredito: CONFIRMADO.**

### Evidência no código

- `apps/daemon/gateway_backend.blood:185-265` (`backend_call_plugin_locked`):
  depois de admitir o RPC via `coord.handle_http_plugin_rpc`, entra em `while finished is .None`
  (`:218`), faz `workers.items[i].poll()` (`:229-240`), `take_invocations()` (`:242-250`),
  `expire_pending_calls()` (`:251-255`) e termina com `std.sys.Clock.sleep(std.time.millis(1i64))`
  (`:257-259`). Tudo isso é chamado sincronamente pelo handler HTTP dentro de
  `GatewayServer.step()`, que o daemon executa no seu único loop
  (`apps/daemon/main.blood:799-803`).
- O prazo da chamada é `call_timeout_ns_for_route()` (`gateway_backend.blood:197`):
  `RPC_TIMEOUT_NS = 60_000_000_000` (`packages/contracts/limits.blood:52`,
  `packages/contracts/routes.blood:64,139-141`). Logo uma chamada lenta ou pendurada bloqueia
  `/healthz`, novas requisições HTTP, WS, heartbeat CEF, reconciliação de plugins, watcher e
  tratamento de sinal por até 60 s (não há configuração de timeout curto no daemon; os testes
  usam relógio sintético quando precisam do prazo).
- `origin/main` (`crates/zerodeck-server/src/routes/legacy.rs:104-126`): o handler `axum` é
  `async`, usa `tokio::time::timeout(timeout, manager.call_plugin_method(...)).await` e não
  bloqueia o runtime; `/healthz` e WS continuam concorrentes. É regressão da reescrita Blood.

### Teste e saída real

`W4 P1-01 legacy HTTP RPC blocks /healthz and WS ping until the plugin responds`
(`apps/daemon/rpc_w4_validation_tests.blood`): sobe `SlowHttp` cujo método `slow` grava um marker
e faz `await asyncio.sleep(2.0)`. O helper dispara `POST /methods/call_plugin_method` em uma
thread, espera o marker e, em duas threads concorrentes enquanto o HTTP ainda está pendente, mede
`GET /healthz` e um `utilities/ping` WS.

```text
$ docker run ... 'BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "W4 P1-01" --all-errors'
daemon.W4 P1-01 legacy HTTP RPC blocks /healthz and WS ping until the plugin responds (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=SlowHttp pid=32 ...
W4 P1-01 legacy HTTP slow call: health_ms=2004.73601 ws_ms=10.233206 http_status=200 http_elapsed_ms=2009.016939
...
W4 P1-01 legacy HTTP slow call: health_ms=1996.753145 ws_ms=1994.929047 http_status=200 http_elapsed_ms=2005.913103
blood failure: assert failed in daemon:... (apps/daemon/rpc_w4_validation_tests.blood:734)
P1-01 REPRODUCED: /healthz latency 1996.753145ms and WS ping 1994.929047ms while legacy HTTP RPC slept 2s (http=2005.913103ms, expected both <250ms)
listed=0 picked=1 executed=1 passed=0 failed=1 skipped=0 refused=0
```

Observação: a primeira rodada expôs um erro do próprio teste (media WS depois de `/healthz` já
ter desbloqueado o daemon, resultando em `ws_ms=10ms`); a versão final mede ambos em paralelo
enquanto o HTTP ainda está pendente e falha com os dois números (~1995 ms).

---

## P1-02 — respostas WS consumidas/descartadas durante RPC HTTP

**Veredito: CONFIRMADO.**

### Evidência no código

- `apps/daemon/gateway_backend.blood:112-120` (`backend_handle_outputs`) percorre `Vec<OutboundWs>`
  e só aceita `item.token_raw == 0u64` (token sintético do HTTP legado). Qualquer frame de cliente
  WS é simplesmente ignorado.
- `apps/daemon/gateway_backend.blood:229-255`: dentro do loop do RPC HTTP, cada resposta lida de
  `workers.items[i].poll()` é entregue a `coord.complete_ipc(now, pname, rep)`. Esse método
  (`apps/daemon/dispatch.blood:964-1005`) remove a chamada de `coord.pending`, completa o replay
  cache com o frame e devolve `OutboundWs` para **todos** os subscribers (incluindo o token WS).
  O retorno é passado a `backend_handle_outputs`, que descarta os tokens != 0. Como `pending` já
  foi removido e o cache marcado completo, o frame WS nunca é entregue depois — é perda
  definitiva, não atraso.
- O mesmo descarte atinge erros de `dispatch_invoke_plugin` (`:245-248`) e timeouts de
  `expire_pending_calls` (`:221-225,252-255`) para chamadas WS concorrentes.
- `origin/main` (`crates/zerodeck-server/src/ws/socket.rs:330-420`): cada chamada WS vira uma task
  própria aguardando `watch`/cache; o handler HTTP legado é outra task `axum` independente, sem
  filtro por token interno. Regressão da unificação Blood.

### Teste e saída real

`W4 P1-02 concurrent WS reply is lost while legacy HTTP RPC completes`
(`apps/daemon/rpc_w4_validation_tests.blood`): plugin `RacePlug.wait_file` coordena por arquivos
`start/release/done` para variar a ordem de chegada com o daemon real. Três cenários na mesma
conexão WS:

- `ws_first`: resposta WS produzida antes da resposta HTTP (HTTP ainda pendente no loop);
- `both`: `ws_release` e `http_release` liberados simultaneamente (mesma rodada de poll);
- `http_first`: resposta HTTP termina antes de liberar a resposta WS (controle).

```text
$ docker run ... 'BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "W4 P1-02" --all-errors'
daemon.W4 P1-02 concurrent WS reply is lost while legacy HTTP RPC completes (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=RacePlug ...
W4 P1-02 races: ws_first:frames=0,got=false,http=200,body={"success":true,"result":"http-0"} both:frames=0,got=false,http=200,body={"success":true,"result":"http-1"} http_first:frames=1,got=true,http=200,body={"success":true,"result":"http-2"}
blood failure: assert failed in daemon:... (apps/daemon/rpc_w4_validation_tests.blood:792)
P1-02 REPRODUCED: ws_first=ws_id_100_lost; both=ws_id_101_lost; ( ws_first:frames=0,got=false,http=200,body={"success":true,"result":"http-0"} both:frames=0,got=false,http=200,body={"success":true,"result":"http-1"} http_first:frames=1,got=true,http=200,body={"success":true,"result":"http-2"})
listed=0 picked=1 executed=1 passed=0 failed=1 skipped=0 refused=0
```

`http_first` recebeu `"http-2"` normalmente porque o RPC HTTP já havia retornado antes de a
resposta WS chegar; nos cenários em que a resposta WS coincide com o loop HTTP, o cliente WS
ficou sem resposta.

---

## P1-03 — timeout libera o coordinator mas não o worker

**Veredito: CONFIRMADO.**

### Evidência no código

- `apps/daemon/dispatch.blood:900-930` (`expire_pending_calls`) remove a chamada de
  `coord.pending`, completa o replay cache com `CallTimeoutError` e libera permits.
- `apps/daemon/worker.blood:1702-1732` (`enqueue_call`) recusa quando
  `w.in_flight_calls >= WORKER_MAX_CONCURRENT_CALLS` (`contracts.limits.WORKER_MAX_CONCURRENT_CALLS = 16`,
  `packages/contracts/limits.blood:36`). O decremento só acontece em
  `process_buffered_lines` quando uma resposta IPC é lida (`worker.blood:1673-1678`).
- Logo após 16 chamadas expiradas, o coordinator/cache estão vazios, mas o worker vivo continua
  com `in_flight_calls = 16`; a 17ª chamada é admitida como `InvokePlugin` pelo coordinator
  (`plugin_active_calls` enxerga `pending` vazio) e falha em `dispatch_invoke_plugin`
  (`main.blood:108-133`) com `fail_ipc(..., "WorkerStopped", ...)`, mesmo o worker estando vivo.
- `origin/main` (`crates/zerodeck-plugin-host/src/supervisor.rs:603-698`): `call_slots` é um
  `SemaphorePermit` local à future de `call_method`; no timeout/cancelamento o `_slot` é dropado e
  o waiter é removido por `PendingWaiterGuard` (`:641-660`), portanto o supervisor aceita novas
  chamadas enquanto o worker ainda executa o método antigo. Regressão Blood.

### Teste e saída real

`W4 P1-03 worker in_flight_calls stays at 16 after coordinator timeout and rejects the 17th call`
(`apps/daemon/rpc_w4_validation_tests.blood`): plugin real `HangPlug.hang` só retorna quando um
arquivo de liberação existe. O teste admite e despacha 16 chamadas em `t0`, expira o coordinator
em `t0 + 60 s` (sem esperar em tempo real; não existe knob de timeout no daemon), verifica
`pending=0`/cache liberado, tenta a 17ª e depois libera o plugin para medir o caminho de respostas
tardias.

```text
$ docker run ... 'BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "W4 P1-03" --all-errors'
daemon.W4 P1-03 worker in_flight_calls stays at 16 after coordinator timeout and rejects the 17th call (depth 0, Direct) native
  fail cases=1: W4 P1-03 after timeout: pending=0 worker_in_flight=16 alive=true 17th_outputs=1 refused=true text={"type":-1,"id":17,"error":{"name":"WorkerStopped","error":"failed to write IPC call to `HangPlug`","traceback":null}} late_replies=16 late_outputs=0 in_flight_after_late=0
blood failure: assert failed in daemon:... (apps/daemon/rpc_w4_validation_tests.blood:931)
P1-03 REPRODUCED: after coordinator expiry the live worker (in_flight=16) refused the 17th call with WorkerStopped: {"type":-1,"id":17,"error":{"name":"WorkerStopped","error":"failed to write IPC call to `HangPlug`","traceback":null}}; late replies=16 late_outputs=0 in_flight_after_late=0
listed=0 picked=1 executed=1 passed=0 failed=1 skipped=0 refused=0
```

O caminho de completions/replay com respostas tardias não corrompe nada: as 16 respostas tardias
chegam, `complete_ipc` encontra `pending` vazio e devolve 0 frames (`late_outputs=0`), e o worker
finalmente volta a `in_flight=0`. O problema é a janela entre o timeout do coordinator e a
chegada (ou nunca chegada) da resposta: durante ela, o worker vivo recusa novas chamadas.

---

## P1-08 — `DISCARD` produzido e ignorado na atualização de plugins

**Veredito: CONFIRMADO (upgrade) + extensão para disable/uninstall/reload.**

### Call sites de `discard_plugin_calls`

Busca em produção:

```text
apps/daemon/plugin_runtime.blood:1136:  let _ = coord.discard_plugin_calls(now_ns, prev_name)
apps/daemon/main.blood:295:             let outs = coord.discard_plugin_calls(now_ns, pname)
apps/daemon/dispatch.blood:1046:        pub fn CallCoordinator.discard_plugin_calls(
```

- `main.blood:285-299` (crash detectado em `poll_workers`): **correto**, itera `outs` e enfileira
  cada frame em `ws_loop` via `enqueue_to_token`.
- `plugin_runtime.blood:1132-1139` (upgrade com worker ativo): **ignora o retorno** com
  `let _ = ...`; os `OutboundWs` com `ReplyFrame.Discard { id }` (`dispatch.blood:1046-1068`) são
  descartados e nenhum cliente recebe `type:2`.
- `disable`, `uninstall` e `reload` **não chamam `discard_plugin_calls` em nenhum ponto**:
  `set_plugin_disabled` (`plugin_runtime.blood:1186-1220`), `uninstall_plugin_managed`
  (`:1288-1339`), `reload_plugin_managed` (`:1238-1285`) e o watcher de hot reload
  (`watch_runtime.blood:185-218`) apenas marcam mutação/fila e deixam o worker ser parado depois
  em `reconcile_plugin_workers_at` (`plugin_reconcile.blood:330-373`) com `let _ = w.stop()`
  (`:365`), sem notificar `coord.pending`. As chamadas pendentes ficam até o timeout de 60 s.
- `rollback_replacement` (`plugin_transaction.blood:155-163`) também para o worker candidato via
  `stop_worker_by_name` (`:89-106`) sem `discard_plugin_calls`.
- `origin/main`: upgrade/disable/uninstall param o worker e o supervisor falha os waiters
  pendentes com `WorkerStopped` (`crates/zerodeck-plugin-host/src/supervisor.rs:823,1918-1930`,
  `crates/zerodeck-core/src/manager.rs:611-620`); o cliente WS/HTTP recebe erro/frame, não fica
  pendurado. Regressão Blood.

### Testes e saídas reais

**Upgrade** — `W4 P1-08 plugin upgrade drops the DISCARD frame of a pending call`
(`apps/daemon/rpc_w4_validation_tests.blood`): plugin `RpcUpgrade` v1 recebe chamada WS `hang`
(id 10) que fica pendente; cliente envia `loader/install_plugin` (id 11) com zip v2 válido; o
upgrade retorna sucesso (`replaced_existing:true`), o novo worker v2 responde `ping` com `"v2"`,
mas nenhum frame `id:10`/`type:2` chega ao cliente.

```text
$ docker run ... 'BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "W4 P1-08 plugin upgrade" --all-errors'
daemon.W4 P1-08 plugin upgrade drops the DISCARD frame of a pending call (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=RpcUpgrade ...
W4 P1-08 upgrade frames=1 discard_id10=false ping=true frames= | {"type":1,"id":11,"result":{"name":"RpcUpgrade","directory":"rpc-upgrade","version":"2.0.0","sha256":"e28b974fad97cd188db5185e782c9bce9886f21319ab52ae58c4daa8bd14081c","replaced_existing":true}}
blood failure: assert failed in daemon:... (apps/daemon/rpc_w4_validation_tests.blood:982)
P1-08 REPRODUCED: pending WS call id=10 received no DISCARD/error frame after plugin upgrade; frames=1 | {"type":1,"id":11,...}
listed=0 picked=1 executed=1 passed=0 failed=1 skipped=0 refused=0
```

**Disable/uninstall/reload** — `W4 P1-08 disable, uninstall and reload leave pending calls
hanging without DISCARD`: três plugins reais no mesmo daemon; cada um recebe chamada `hang`
pendente e então `loader/disable_plugin`, `loader/uninstall_plugin` ou `loader/reload_plugin`.
As respostas administrativas retornam `type:1 result:true`, mas nenhum `type:2` para a chamada
pendente chega em ~1 s.

```text
$ docker run ... 'BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "W4 P1-08 disable" --all-errors'
daemon.W4 P1-08 disable, uninstall and reload leave pending calls hanging without DISCARD (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=RpcDisable ... RpcReload ... RpcUninstall ...
W4 P1-08 lifecycle: disable:frames=1,discard=false uninstall:frames=1,discard=false reload:frames=1,discard=false
blood failure: assert failed in daemon:... (apps/daemon/rpc_w4_validation_tests.blood:1041)
P1-08 REPRODUCED: disable=no_discard; uninstall=no_discard; reload=no_discard; ( disable:frames=1,discard=false uninstall:frames=1,discard=false reload:frames=1,discard=false) raw={"scenarios": {"disable": {"frames": ["{\"type\":1,\"id\":21,\"result\":true}"], "discard_seen": false}, "uninstall": {"frames": ["{\"type\":1,\"id\":31,\"result\":true}"], "discard_seen": false}, "reload": {"frames": ["{\"type\":1,\"id\":41,\"result\":true}"], "discard_seen": false}}}
listed=0 picked=1 executed=1 passed=0 failed=1 skipped=0 refused=0
```

---

## Riscos que a revisão não viu

1. **P1-01 não é só `/healthz`/WS:** enquanto `backend_call_plugin_locked` roda dentro de
   `server.step()`, ficam parados também `step_cef`/heartbeat CEF, `poll_workers`,
   `reconcile_plugin_workers_at`, `persist_settings_if_dirty`, `refresh_update_status_at`,
   `watch_tick_locked`, drenagem de assinais/shutdown e adoção de WS novos. No pior caso o
   reactor fica 60 s parado e o `SIGTERM`/drenagem de 12 s não avança durante a chamada HTTP.
2. **P1-02 também perde erros e timeouts alheios:** o filtro `token_raw == 0` em
   `backend_handle_outputs` descarta, além de replies, os frames de erro produzidos por
   `dispatch_invoke_plugin` (ex.: plugin desabilitado/ausente) e os frames de timeout de
   `expire_pending_calls` para qualquer cliente WS concorrente. Como `complete_ipc` já removeu a
   entrada de `pending` e gravou no replay cache, o dano é permanente na conexão viva; só um
   `FULL_SYNC` de reconexão poderia recuperar o estado, e chamadas não replay-safe ficam
   indeterminadas para o cliente.
3. **P1-03 não recupera o worker sozinho:** se as 16 respostas nunca chegarem (plugin travado ou
   método que ignora cancelamento), `in_flight_calls` fica 16 para sempre; o worker continua
   reportado vivo, o coordinator está vazio e todas as chamadas seguintes recebem
   `WorkerStopped` (mensagem enganosa: o worker não parou). Não há cancelamento por IPC nem
   decremento por timeout; só a chegada tardia das respostas zera o contador. Também não há
   `promote_waiting()` após o timeout do coordinator (ele só ocorre em expire/complete/fail), e
   chamadas já enfileiradas no coordinator para o mesmo plugin podem ser promovidas para
   `InvokePlugin` e falhar em série com `WorkerStopped` enquanto o contador local está saturado.
4. **P1-08 tem lacunas além do `let _ =`:** `discard_plugin_calls` não chama `promote_waiting()`
   depois de completar as chamadas descartadas (diferente de `expire_pending_calls` e
   `fail_ipc`), então chamadas enfileiradas esperando permit podem não ser promovidas até outro
   evento; o caminho de falha do upgrade (`rollback_replacement` →
   `stop_worker_by_name`) também para worker sem `discard_plugin_calls`; disable/uninstall/reload
   e o hot reload do watcher caem no `reconcile_plugin_workers_at` que remove o worker da tabela
   sem transição de `dead` observada por `poll_workers` (logo nem o caminho correto de crash em
   `main.blood:295` dispara), deixando pendências até 60 s.
5. **Lacuna de testabilidade/contrato:** não existe configuração de `rpc_timeout`/deadline no
   daemon Blood (constantes fixas em `packages/contracts`), diferente do `rpc_timeout` de
   `ServerConfig` no Rust (`crates/zerodeck-server/src/state.rs:81,112`). Testes de integração
   com o daemon real só conseguem reproduzir P1-03 com relógio sintético ou esperando 60 s; um
   teste de regressão de timeout no daemon real fica lento/instável sem um knob de teste.
