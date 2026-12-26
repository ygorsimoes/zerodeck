# Validação independente — wave 3, gateway HTTP, CEF, controller e limites (2.2 + tabela §3)

- **Data:** 2026-12-25
- **Base:** `refactor/zerodeck-blood`, head `45aee7e` (PR #127), worktree `ygorsimoes/zd-w3-gateway`.
  Referência Rust antiga: `origin/main` (`git show origin/main:<path>`).
- **Ambiente:** tudo executado em Docker, a partir da raiz do worktree, com a imagem
  `zerodeck-blood-dev:0.0.22-verify`, usuário `0:0`, cache Blood em `/root/.cache/blood` e
  temporários dos testes em `/var/tmp` / `/var/lib`. Nenhum arquivo de produção foi alterado.
- **Escopo:** validação, testes de regressão e notas apenas. Os testes novos afirmam o contrato
  documentado e, os que reproduzem defeitos confirmados, ficam vermelhos no código atual.

## Resumo executivo

| Achado | Veredito | Evidência principal |
|---|---|---|
| **W3-2.2 (P1)** `/cef/status`, `/cef/bootstrap`, `/cef/reset` sempre 503 | **CONFIRMADO** | `gateway.blood:552-554` devolve 503 fixo; `cef_runtime.blood` existe mas o gateway não tem acesso ao supervisor; teste novo com daemon real retorna `503 CEF supervisor is not running` |
| **W3-3.x (P1)** RPC HTTP legado `call_plugin_method` responde 503 | **CONFIRMADO** | `gateway.blood:443-508` termina sempre em 503; teste novo com worker real: WS funciona, HTTP devolve `503 {"success":false,"result":"plugin manager is not initialized"}` |
| **W3-3.x (P1)** `bootstrap`, `unquarantine`, `adopt-plugin` ausentes no `zerodeckctl` | **CONFIRMADO** | `main.blood:536-550` rejeita os três nomes; `main.blood:726-868` não os despacha; parser também não aceita `--directory`/`--expected-name`/`--prepare`/`--confirm`/`--convert-existing-zerodeck` |
| **W3-3.x (P2)** limite HTTP 1 MiB do reactor vs 16 MiB do `/fetch` | **REFUTADO** (sem defeito funcional no estado atual) | `/fetch` registra `RoutePolicy { max_body: 16 MiB }` em `route_table.blood:56-63`, que sobrescreve `Config.max_body`; teste live com POST de 2 MiB chega ao handler (403 de política de loopback, não 413) e 16 MiB+1 retorna 413 |
| **W3-3.x (P2)** status de atualização carregado só no startup | **CONFIRMADO** | `main.blood:472` carrega `update_status_raw` uma vez; `ws_routes.blood:145-171` só serializa esse snapshot; teste novo grava novo `update-check.json` após o startup e recebe o valor antigo |
| **W3-3.x (P2)** watcher de hot reload debug não conectado | **CONFIRMADO** | `inventory/watch.blood` é só domínio puro; `plugin_runtime.blood:1204,1398` fixa `is_debug: false`; nenhum watcher/evento é ligado no daemon; teste novo não observa `zerodeck/plugin_reloaded` nem troca de versão do plugin |

## Testes criados

- `apps/daemon/gateway_validation_tests.blood`
  - `CEF HTTP endpoints return live supervisor status and JSON instead of 503`
  - `legacy HTTP call_plugin_method reaches the live plugin worker like WS does`
  - `update_status reflects a controller snapshot written after daemon startup`
  - `debug plugin hot reload is watched and emits reload events`
- `apps/controller/cli_validation_tests.blood`
  - `unquarantine CLI removes a reviewed digest from update state`
  - `bootstrap CLI checks a verified generation and parses its documented flags`
  - `adopt-plugin CLI publishes a verified local archive into the root plugin store`
- `packages/runtime/gateway_http/gateway_validation_tests.blood`
  - `fetch route accepts a 2 MiB request body (route cap 16 MiB overrides reactor 1 MiB default)`
  - `fetch route still rejects 16 MiB + 1 before reading the body`

Os testes de daemon sobem o `run_daemon_with_ready` real e usam um processo filho Python
(iniciado com `processes.SpawnRequest`) que espera o `READY` herdado pelo socketpair, exercita
HTTP/WebSocket reais e envia `SIGTERM` para o pai ao final. Isso evita `fork` de worker sobre
`extern` não-shareable (`notify.NotifySys`) e testa o caminho de produção, incluindo workers Python.

---

## Achado W3-2.2 — endpoints CEF sempre 503 (P1)

**Veredito: CONFIRMADO.**

### Evidência no código

- `packages/runtime/gateway_http/gateway.blood:552-554`:
  `ROUTE_CEF_STATUS | ROUTE_CEF_BOOTSTRAP | ROUTE_CEF_RESET => http.Response.text(503u16, "CEF supervisor is not running")`.
  O handler não recebe `CallCoordinator`, `steam.CefMachine` nem serviço de supervisor.
- `packages/runtime/gateway_http/server.blood:466` chama `handle_http_request_with_assets(cfg, mut req)`
  no handler live; `GatewayServer.open` (`server.blood:547-550`) só recebe `GatewayServerConfig`,
  `GatewayConfig` e `WsDetachQueue`. Não existe parâmetro/rota de injeção do supervisor.
- `apps/daemon/cef_runtime.blood:40-48` implementa `cef_status_json`, `:268-301` implementa
  `cef_bootstrap_route` e `:303-314` implementa `cef_reset_route`; `apps/daemon/main.blood:600`
  inicializa o supervisor com `init_cef(mut coord, cfg, bound_port)` e `:626` chama `step_cef`,
  mas o gateway HTTP nunca consulta `coord`.
- `apps/daemon/vertical_slice_tests.blood:1037-1041` e
  `packages/runtime/gateway_http/route_tests.blood:128-144` fixam o 503 como comportamento
  esperado, mesmo o teste de route dizendo “report unavailable supervisor”. Esses testes precisam
  ser revistos quando a correção ligar o supervisor.
- `origin/main` (`crates/zerodeck-server/src/routes/mod.rs:160-245`): quando
  `state.cef_supervisor()` existe, `/cef/status` devolve `CefStatusReply` JSON, `/cef/bootstrap`
  aceita o report (200 `{"accepted":true}`, 409 stale, 400 inválido) e `/cef/reset` devolve
  `{"reset":bool,"status":...}`; o 503 só ocorre sem supervisor. `zerodeckd` inicia o supervisor
  em `crates/zerodeckd/src/main.rs` (`start_cef`). Portanto, com CEF ligado, o 503 fixo é uma
  regressão de compatibilidade do rewrite Blood, não uma lacuna de contrato.

### Caminhos alternativos verificados

- Existem rotas WS `zerodeck/cef/confirm` e `zerodeck/cef/heartbeat`
  (`apps/daemon/ws_routes.blood:442-444`, já exercitadas em `apps/daemon/wiring_tests.blood:897-926`),
  mas elas não substituem `/cef/status`, `/cef/bootstrap` nem `/cef/reset`.
- O frontend usa diretamente `GET /cef/status` (`frontend/src/qam/app.ts:94`) e
  `POST /cef/bootstrap` (`frontend/src/cef-report.ts:75`); o controller usa `POST /cef/reset`
  (`apps/controller/operations_qam.blood:349`). Não há rota alternativa para status/bootstrap/reset.

### Teste e saída real

`docker run ... zerodeck-blood-dev:0.0.22-verify sh -lc 'export PATH=/opt/blood/bin:$PATH;
BLOOD_OFFLINE=1 blood test --engine native apps/daemon -k "live supervisor" --all-errors'`

```text
daemon.CEF HTTP endpoints return live supervisor status and JSON instead of 503 (depth 0, Direct) native
  fail cases=1: ... zerodeckd listening on http://127.0.0.1:46055 ...
blood failure: assert failed in daemon:... (apps/daemon/gateway_validation_tests.blood:441)
GET /cef/status returned 503: CEF supervisor is not running
```

O teste confirma que o daemon realmente inicializou (`init_cef` no caminho de startup) e ainda
assim recebe 503; o mesmo teste também exige `200` e JSON para `/cef/reset` e `400` (parse do
report inválido, não 503) para `/cef/bootstrap`.

---

## Achado W3-3.x — RPC HTTP legado devolve 503 (P1)

**Veredito: CONFIRMADO.**

### Evidência no código

- `packages/runtime/gateway_http/gateway.blood:443-508` (`legacy_call_method_response`): após
  validar JSON, `plugin_name`/`method_name` e checar o catálogo via `PluginAssetLoader.plugin_names()`,
  a última linha (`:508`) é fixa:
  `json_response(503u16, "{\"success\":false,\"result\":\"plugin manager is not initialized\"}")`.
- O parser local lê apenas `plugin_name`, `method_name` e `legacy` (`:465-489`); **ignora o campo
  `args`** documentado em `docs/architecture/wire-protocol.md:53-56` e não infere `legacy` por
  `api_version` do plugin. Mesmo que o 503 fosse substituído, um call com `args` continuaria
  incorreto sem adaptar esse parser.
- `handle_http_request_with_assets` só recebe `PluginAssetLoader`; o `GatewayServer` não recebe o
  `CallCoordinator` nem os workers, então a rota não tem como despachar para um plugin real.
- Testes existentes fixam o defeito: `packages/runtime/gateway_http/route_tests.blood:177-180`
  espera 503 para `ci-echo` conhecido, e `apps/daemon/vertical_slice_tests.blood:1031-1041` cobre
  `ping`/`403`/CEF mas não `call_plugin_method` com worker vivo.
- `origin/main` (`crates/zerodeck-server/src/routes/legacy.rs:22-185`): `call_plugin_method`
  desserializa `{plugin_name, method_name, args?, legacy?}`, chama `manager.call_plugin_method`
  com timeout e devolve 200 com `success:true`/`result` (ou erro tipado). O equivalente WS já
  funciona no Blood (`apps/daemon/dispatch.blood:544-599`, `ws_routes.blood`).

### Caminho alternativo

O caminho WS `loader/call_plugin_method` funciona e foi usado no próprio teste como controle:
o mesmo plugin `ci-echo` responde `{"type":1,...,"result":{"plugin":"CI Echo","value":"hello"}}`
via WS. Isso isola a quebra ao endpoint HTTP legado `POST /methods/call_plugin_method`, que
continua documentado para compatibilidade de clientes existentes.

### Teste e saída real

`docker run ... sh -lc 'export PATH=/opt/blood/bin:$PATH; BLOOD_OFFLINE=1 blood test --engine
native apps/daemon -k "live plugin worker" --all-errors'`

```text
daemon.legacy HTTP call_plugin_method reaches the live plugin worker like WS does (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=ci-echo pid=36 ...
blood failure: assert failed in daemon:... (apps/daemon/gateway_validation_tests.blood:475)
POST /methods/call_plugin_method returned 503: {"success":false,"result":"plugin manager is not initialized"}
```

O teste primeiro confirma que o worker `ci-echo` está vivo e que o WS retorna `CI Echo/hello`;
depois exige 200 + `"success":true` no HTTP legado e falha no atual 503.

---

## Achado W3-3.x — subcomandos ausentes no `zerodeckctl` (P1)

**Veredito: CONFIRMADO (os três sub-achados).**

### Evidência no código

- `apps/controller/main.blood:536-550` (`main_validate`) só aceita a lista atual de subcomandos;
  `bootstrap`, `unquarantine` e `adopt-plugin` caem em
  `main_usage("unrecognized subcommand '...'")` (exit 2).
- `apps/controller/main.blood:726-868` (`main_dispatch`) não possui braço para nenhum dos três;
  o fallback em `:867` repete `unrecognized subcommand`.
- O parser também não aceita as flags documentadas do Rust: não há `--directory` nem
  `--expected-name` para `adopt-plugin` (o primeiro flag desconhecido já falha com
  `unexpected argument '--directory' found`), e não há `--prepare`, `--confirm` nem
  `--convert-existing-zerodeck` para `bootstrap`. Além disso, `--generation` está mapeado para
  `cli.generation_archive` (`main.blood:337-340`), campo usado por `repair --generation-archive`
  (`:797`), e não para uma geração de bootstrap.
- A ajuda (`main.blood:482-484`) e `main_json_supported` (`:504-510`) também omitem os comandos.
- `origin/main:crates/zerodeck-updater/src/main.rs:254-305` declara `Bootstrap`, `Unquarantine` e
  `AdoptPlugin` (este último root-only, com `plugin_root`, `archive`, `sha256`, `directory`,
  `expected_name`); o despacho está em `:859-890` e as implementações em
  `run_bootstrap`/`run_unquarantine`/`run_adopt_plugin` (`:3143-3228,5531-5543`), apoiadas em
  `crates/zerodeck-updater/src/bootstrap.rs` e `plugin_adoption.rs`.
- Existem apenas decisões puras em `packages/lifecycle/host/install_bootstrap.blood` e
  `packages/lifecycle/host/adoption.blood`; não há operação/adaptador de I/O no controller que as
  invoque.

### Caminhos alternativos

- `unquarantine`: não há outro comando que limpe `state.quarantined`; `doctor` só reporta a
  quarentena (`apps/controller/doctor.blood:782-789`) e `rollback`/`switch` recusam geração
  quarentenada (`operations_activate.blood:46-52`). Sem o comando, uma geração em quarentena fica
  permanentemente inutilizável.
- `bootstrap`: não há equivalente; `update/switch/repair` não fazem bootstrap administrativo de
  geração já extraída nem `--prepare/--confirm`.
- `adopt-plugin`: crítico para o modelo de privilégio. O daemon se recusa a instalar/substituir
  plugin `"root"` quando roda como root (`apps/daemon/plugin_runtime.blood` usa
  `plugins.check_privileged_admin`), e o único caminho documentado para publicar código
  privilegiado é `zerodeckctl adopt-plugin` (`docs/architecture/wire-protocol.md:79`). Sem ele,
  não existe caminho de adoção de plugin root no Blood.

### Testes e saídas reais

`docker run ... sh -lc 'export PATH=/opt/blood/bin:$PATH; BLOOD_OFFLINE=1 blood test --engine
native apps/controller -k "unquarantine CLI" -k "bootstrap CLI checks" -k "adopt-plugin CLI"
--all-errors'`

```text
controller.adopt-plugin CLI publishes a verified local archive into the root plugin store
adopt-plugin exited 2: stdout= stderr=zerodeckctl: unexpected argument '--directory' found

controller.bootstrap CLI checks a verified generation and parses its documented flags
bootstrap exited 2: stdout= stderr=zerodeckctl: unrecognized subcommand 'bootstrap'

controller.unquarantine CLI removes a reviewed digest from update state
unquarantine exited 2: stdout= stderr=zerodeckctl: unrecognized subcommand 'unquarantine'
```

O teste de `bootstrap` monta uma geração válida conforme `storage.GenerationLayout`
(`bin/zerodeckd` 0755, `frontend/`, `python/`, `release.json` schema 1) e exige exit 0 com
`bootstrap check passed`, sem criar `current` nem `state/update.json`; também exige que
`--convert-existing-zerodeck`, `--prepare` e `--confirm` sejam aceitos pelo parser. O teste de
`adopt-plugin` roda como root (guarda explícita para euid != 0), usa o ZIP fixture com SHA-256
calculado, plugin root absoluto sob `/var/lib` com ancestrais seguros, systemctl falso inativo e
exige o plugin publicado em `<plugin_root>/plugins/AdoptedPlug/plugin.json`.

---

## Achado W3-3.x — limite HTTP de 1 MiB no reactor vs 16 MiB do `/fetch` (P2)

**Veredito: REFUTADO no estado atual.**

### Evidência no código

- `packages/runtime/gateway_http/server.blood:594-599` configura o reactor com
  `http.Config { max_body: 1048576u64, ... }`. Isso é o default de 1 MiB do reactor para rotas
  sem política própria.
- Porém `packages/runtime/gateway_http/route_table.blood:56-63` registra as seis entradas de
  `ROUTE_FETCH*` com `http.RoutePolicy { max_body: MAX_FETCH_BODY_BYTES }`, e
  `MAX_FETCH_BODY_BYTES = 16 MiB` (`packages/runtime/gateway_http/gateway.blood:41`).
- O `pkg/http` usado pelo workspace (`server/app_service.blood:308-336` no cache da toolchain)
  aplica `PolicySummary.max_body` do match da rota ao `read_body` e, para rota com limite
  explícito, sobrescreve `Config.max_body`; logo o POST grande em `/fetch` é lido com teto de
  16 MiB, não 1 MiB. O `server.blood` também não cria um `Conn.with_limits` que restrinja isso.
- `docs/architecture/wire-protocol.md:45` documenta 16 MiB para `/fetch` e o teste de limite da
  rota confirma 16 MiB; não há contradição funcional no estado atual.

### Teste e saída real

`docker run ... sh -lc 'export PATH=/opt/blood/bin:$PATH; BLOOD_OFFLINE=1 blood test --engine
native packages/runtime/gateway_http -k "fetch route accepts a 2 MiB" -k "fetch route still
rejects 16 MiB" --all-errors'`

```text
ok listed=0 picked=2 executed=2 passed=2 failed=0 skipped=0 refused=0
```

Os dois testes passam no código atual: enviam um POST real ao `GatewayServer` live com
`Content-Length: 2097152` (2 MiB, entre 1 e 16 MiB) e recebem `403` da política de rede de
loopback — o handler só é chamado depois de o corpo ser bufferizado, portanto não houve `413` do
reactor; em seguida enviam `Content-Length: 16777217` (16 MiB + 1) sem corpo e recebem `413`
antes da leitura do corpo. Se a hipótese do achado estivesse correta, o primeiro caso teria
retornado `413` em 1 MiB.

**Observação:** o achado só se tornaria real se o `RoutePolicy` de `/fetch` fosse removido ou se
outra rota futura de corpo grande dependesse do `Config.max_body` global; por isso o risco de
regressão permanece documentado abaixo.

---

## Achado W3-3.x — status de atualização só carregado no startup (P2)

**Veredito: CONFIRMADO.**

### Evidência no código

- `apps/daemon/main.blood:472` faz
  `coord.update_status_raw = load_update_status_raw(cfg.update_status_path.clone())` uma única
  vez, durante a construção do `CallCoordinator` no startup.
- `apps/daemon/dispatch.blood:164` guarda `update_status_raw: Option<str>` em memória.
- `apps/daemon/ws_routes.blood:145-171` (`update_status_reply_json`) apenas lê
  `coord.update_status_raw`; não há leitura de arquivo nem mtime/refresh. `grep -rn
  "update_status_raw" apps/daemon` mostra apenas a carga de `main.blood:472`, o campo/defaults e
  a leitura do handler; nada reatribui após o startup.
- `origin/main` (`crates/zerodeck-server/src/ws/dispatch.rs:406-435`) chama
  `read_update_check_async(config.update_status_path.clone())` em **cada** requisição
  `zerodeck/update_status`, com distinção `Missing`/`Unreadable`/`Present`; `update_status.rs`
  lê o arquivo a cada chamada. O daemon Blood congela o snapshot e não acompanha o controller.

### Caminho alternativo

Não existe endpoint HTTP para `zerodeck/update_status`; a UI usa o WS (veja
`frontend/src/` e `docs/architecture/wire-protocol.md`). `zerodeck/system/status` é o status
administrativo/QAM, não o snapshot de `update-check.json`. Portanto, após `zerodeckctl update`
gravar um novo `state/update-check.json`, o painel continua mostrando `never`/o valor antigo até
reiniciar o daemon.

### Teste e saída real

`docker run ... sh -lc 'export PATH=/opt/blood/bin:$PATH; BLOOD_OFFLINE=1 blood test --engine
native apps/daemon -k "update_status reflects" --all-errors'`

```text
daemon.update_status reflects a controller snapshot written after daemon startup
blood failure: ... (apps/daemon/gateway_validation_tests.blood:497)
update_status stayed stale: first={"type":1,"id":1,"result":{"installed":{"version":"0.1.7","build_id":"gv-test","safe_mode":false,"python_host_ready":true},"update":{"schema":1,"outcome":"never"}}} second={"type":1,"id":2,"result":{"installed":{"version":"0.1.7","build_id":"gv-test","safe_mode":false,"python_host_ready":true},"update":{"schema":1,"outcome":"never"}}}
```

O teste escreve `{"schema":1,"outcome":"never"}` antes do startup, chama o WS e depois substitui o
arquivo por `{"schema":1,"outcome":"checked","checked_at":2}`; a segunda resposta continua
devolvendo `{"schema":1,"outcome":"never"}`.

---

## Achado W3-3.x — watcher de hot reload debug não conectado (P2)

**Veredito: CONFIRMADO.**

### Evidência no código

- `packages/runtime/inventory/watch.blood` contém apenas decisões puras (`classify_event`,
  `mark_dirty`, `take_due`, `should_trigger_reload`, `snapshot_changed`); não há adaptador de
  inotify/sweep nem chamada disso no daemon. `grep -rn "watch\." apps/daemon
  packages/runtime` só encontra testes/`watch.blood`; não há watcher no loop de `main.blood`.
- `apps/daemon/plugin_runtime.blood:1204` e `:1398` fixam `is_debug: false` ao construir
  `plugins.PluginEntry` para `loader/get_plugins` e `zerodeck/health`.
  `apps/daemon/worker.blood:106-161,210-216` (`parse_manifest_fields`/`discover_single_plugin`)
  lê `flags` mas só extrai `root`; `DiscoveredPlugin` nem possui campo `is_debug`. Assim um
  `plugin.json` com `"flags":["debug"]` é descoberto como plugin comum e nunca entra em
  `plugins.debug_plugins_for_watch` (`packages/runtime/plugins/lifecycle.blood:445-460`).
- `apps/daemon/main.blood:643-663` só despacha mensagens WS e poleia workers; não inicia watcher
  nem emite eventos. `grep -rn "plugin_reloaded\|frontend_reloaded\|loader/plugins_changed"
  apps/daemon` não encontra emissor. `apps/daemon/dispatch.blood:27` só codifica
  `replay.ReplyFrame` (REPLY/ERROR/DISCARD); não há frame `type:5 EVENT` no daemon.
- `origin/main` (`crates/zerodeckd/src/main.rs:852-866`, `crates/zerodeck-core/src/watcher.rs`)
  inicia `start_debug_watcher(Arc::clone(&manager))` fora de safe mode; o watcher recarrega o
  backend e emite `zerodeck/plugin_reloaded` / `zerodeck/frontend_reloaded`. O contrato está em
  `docs/architecture/wire-protocol.md:91-92` e o frontend escuta esses eventos em
  `frontend/src/index.ts:452-456`.

### Caminhos alternativos

Existe `loader/reload_plugin` via WS (manual), mas não é equivalente: não observa alterações de
arquivo, não respeita o debounce/snapshot do watcher, não recarrega `dist/` e não emite os eventos
que o frontend consome. Não há rota HTTP alternativa.

### Teste e saída real

`docker run ... sh -lc 'export PATH=/opt/blood/bin:$PATH; BLOOD_OFFLINE=1 blood test --engine
native apps/daemon -k "hot reload is watched" --all-errors'`

```text
daemon.debug plugin hot reload is watched and emits reload events (depth 0, Direct) native
  fail cases=1: ... zerodeckd worker ready plugin=HotReload pid=34 ...
blood failure: ... (apps/daemon/gateway_validation_tests.blood:518)
debug hot reload missing: before={"type":1,"id":1,"result":{"version":1,"value":"hot"}} event= after={"type":1,"id":2,"result":{"version":1,"value":"hot"}}
```

O teste cria `plugin.json` com `"flags":["debug"]`, chama o método antes, reescreve `main.py` com
versão 2 e espera até 8 s por `zerodeck/plugin_reloaded`/`frontend_reloaded`; o evento fica vazio
e a chamada seguinte ainda devolve `version:1`.

---

## Execução agregada

Comando obrigatório (Docker, raiz do worktree):

```bash
docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -5'
```

Saída real (a suíte inteira está vermelha apenas pelos 7 testes de regressão dos achados
confirmados; os 2 testes de `/fetch` passam):

```text
ok: check

  rerun: blood test 'daemon.update_status reflects a controller snapshot written after daemon startup' --engine native
ws_session.arbitrary bytes fed to a session never trap and keep retention bounded (depth 0, Direct) native
  pass cases=8
listed=0 picked=692 executed=692 passed=685 failed=7 skipped=0 refused=0
```

Em uma repetição posterior a suíte marcou `passed=684 failed=8`: o oitavo foi o property test
preexistente `ws_session.arbitrary bytes fed to a session never trap and keep retention bounded`
(não relacionado aos achados); executado isoladamente com
`blood test --engine native packages/runtime/ws_session -k "arbitrary bytes"` voltou a passar
(`pass cases=8`), e o pacote `packages/runtime/ws_session` inteiro passou `20/20`.

Os demais checks obrigatórios também foram executados em Docker:

```text
check-graph: ok (43 pacotes)
check-version: ok (0.1.7)
ok: check
```

---

## Riscos que a revisão não viu

1. **Broadcast de eventos WS está ausente de forma mais ampla no daemon.** O achado do watcher
   cobre `zerodeck/plugin_reloaded`/`frontend_reloaded`, mas o mesmo levantamento mostra que
   `loader/plugins_changed` também não é emitido em `apps/daemon` depois de install/uninstall/
   enable/disable/order mudar o inventário (`plugin_runtime.blood` só incrementa
   `inventory_revision` e marca `plugin_mutation_dirty`). O frontend depende de
   `loader/plugins_changed` e `zerodeck/resync` (`frontend/src/index.ts:430-450`), e o protocolo
   descreve o broadcast em `docs/architecture/wire-protocol.md:89-92`; hoje o cliente só vê
   mudanças ao chamar `loader/get_plugins` ou reconectar. Corrigir só o watcher deixa o restante
   dos eventos ausente.
2. **Flag `debug` é perdida já na descoberta.** Além do watcher não conectado, `parse_manifest_fields`
   em `apps/daemon/worker.blood` não preserva `flags` além de `root`, `DiscoveredPlugin` não tem
   `is_debug` e os dois construtores de `PluginEntry` fixam `is_debug: false`. Um plugin marcado
   `"debug"` nunca será elegível nem se o adaptador de watcher for adicionado sem corrigir o
   modelo/descoberta; o mesmo vale para a resposta de `loader/get_plugins`/`zerodeck/health` caso
   `is_debug` seja exposto no futuro.
3. **Testes existentes fixam os comportamentos errados de CEF e legacy HTTP.** Os testes de
   `packages/runtime/gateway_http/route_tests.blood:128-144` e
   `apps/daemon/vertical_slice_tests.blood:1037-1041` asseguram 503 para `/cef/status`, e
   `route_tests.blood:177-180` assegura 503 para `call_plugin_method` de plugin conhecido. Uma
   correção que não atualize esses testes falhará a suíte legitimamente; eles precisam virar
   teste de supervisor ausente/inativo, não de supervisor ativo.
4. **O parser HTTP legado não lê `args` nem infere `legacy` por `api_version`.** Em
   `gateway.blood:465-489`, só `plugin_name`, `method_name` e o booleano `legacy` são extraídos;
   `args` é descartado e o default de `legacy` não é calculado a partir do `api_version` do
   `plugin.json`. Ligar apenas o dispatcher de plugins sem corrigir isso faria chamadas legadas
   chegarem com argumentos vazios (ou tipo errado) e possivelmente no modo `legacy` errado,
   divergindo de `docs/architecture/wire-protocol.md:53-56` e do Rust
   `routes/legacy.rs:47-105`.
5. **O parser do controller tem colisão de `--generation` e lacunas de flags/segurança.**
   `--generation` já mapeia para `cli.generation_archive` (`main.blood:337-340`), usado por
   `repair` (`:795-798`). Implementar bootstrap reutilizando esse campo trocaria silenciosamente
   a semântica (caminho de archive vs digest de geração). Também faltam `--prepare`, `--confirm`,
   `--convert-existing-zerodeck`, `--directory` e `--expected-name`; `main_help_text`,
   `main_json_supported` e `main_validate` ainda precisam incluir os três comandos. Em
   `adopt-plugin`, a implementação deve reutilizar as decisões puras de
   `packages/lifecycle/host/adoption.blood` e as verificações de dono/modo/ancestrais seguros:
   uma implementação apressada que apenas extraia o ZIP para `<plugin_root>/plugins` abriria um
   caminho de escrita root-owned sem as recusas de symlink/ancestral/`service_active`/nome de
   manifesto, contrariando a fronteira de privilégio documentada.
6. **Semântica de erro do `update_status` está mais pobre que o Rust.** `load_update_status_raw`
   (`main.blood:359-367`) converte **qualquer** erro de leitura (inclusive `PermissionDenied`) em
   `None`, que `update_status_reply_json` reporta como `{"outcome":"never"}`; o Rust distingue
   arquivo ausente (`never`) de arquivo existente ilegível/corrompido (`unreadable`). Além disso,
   o handler aceita qualquer JSON com `schema == 1` sem desserializar todos os campos tipados de
   `UpdateStatus`, então um snapshot truncado/parcial pode ser repassado ao cliente como
   `checked` valido se contiver apenas `schema:1` e alguns campos.
7. **`/cef/status` não preenche `environment` e `/cef/reset` não limpa marcador persistido.**
   `cef_status_json_from` (`apps/daemon/cef_runtime.blood:27-37`) emite apenas os campos da
   máquina, sem o `environment` (`os`, `client_channel`, `client_running`, `cef_marker`) exigido
   por `CefStatusReply`/`wire-protocol.md:138-157` e consumido por
   `frontend/src/qam/app.ts:101-105,333`. Também não há leitura/remoção do marcador
   `settings/cef-safe-mode.json` no daemon Blood (`grep cef-safe-mode apps/daemon
   packages/runtime/steam` vazio); `cef_reset_route` só reseta a máquina em memória, então o
   contrato de limpar o marcador persistido (e o boot em safe mode persistido) não está coberto
   por essas funções.
8. **O limite global de 1 MiB continua valendo para todas as outras rotas.** O `/fetch` está
   correto apenas porque `route_table.blood:56-63` define um `RoutePolicy.max_body` explícito de
   16 MiB. Qualquer rota nova com corpo grande (por exemplo, um `/cef/bootstrap` com payload
   maior, futuras rotas de RPC) herda 1 MiB de `server.blood:594-599` silenciosamente e retorna
   413 sem um teste de limite próprio; convém manter o teste de 2 MiB e 16 MiB+1 como contrato.
