# Validação independente — wave 3, runtime do plugin worker (2.1, 2.3, 2.8, stdout, remote_binary)

- **Data:** 2026-12-25
- **Base:** branch `refactor/zerodeck-blood`, head `45aee7e` (PR #127)
- **Referência Rust:** `origin/main` (`60461e7a15523d70899c13206f2763059597f260`)
- **Ambiente:** exclusivamente Docker (`zerodeck-blood-dev:0.0.22-verify`); nenhum `blood`, `cargo`, `npm` ou `pip` executado no host; temporários dos testes novos em `/var/tmp`.
- **Escopo:** validação independente; nenhum código de produção foi alterado.

## 1. Veredito consolidado

| Sub-achado | Código principal | Veredito | Teste de regressão novo (falha antes da correção) |
| --- | --- | --- | --- |
| W3-2.1 — eventos `decky.emit()` (`type: 2`) descartados | `apps/daemon/worker.blood:501-555,775-823`; `apps/daemon/main.blood:223-251` | **CONFIRMADO (P1)** | `W3-2.1 decky.emit type 2 events reach WebSocket clients as loader/plugin_event` |
| W3-2.3 — backend nativo nunca é executado | `apps/daemon/worker.blood:595-637`; `apps/daemon/main.blood:517-544`; `apps/daemon/plugin_reconcile.blood:42-47,95` | **CONFIRMADO (P1)** | `W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py` |
| W3-3.x — `remote_binary` sem fluxo real de download/instalação | `apps/daemon/worker.blood:164-199,243-246`; `apps/daemon/plugin_runtime.blood:793-826,925-968` | **CONFIRMADO (P1)** | `W3-3 remote_binary package.json entry is downloaded to bin/ with 0755 and verified bytes` |
| W3-2.8 — limites de IPC/memória e concorrência não aplicados no worker | `apps/daemon/worker.blood:752-823`; `packages/contracts/limits.blood:36-44`; `packages/runtime/plugins/lifecycle.blood:576-620` | **CONFIRMADO (P1)** | 4 testes `W3-2.8 ...` (fluxo sem `\n`, linha >4 MiB, chamada >4 MiB, orçamento de 8 MiB) |
| W3-3.x — stdout/stderr do plugin drenados e descartados | `apps/daemon/worker.blood:781-786` | **CONFIRMADO (P2)** | `W3-3.x raw plugin stdout/stderr lines are logged instead of drained and discarded` |

**Veredito global:** todos os achados centrais são reais e reproduzidos em execução no código Blood atual. Comparando com `origin/main` (Rust), todos são **regressões/lacunas da migração Blood**: o Rust encaminhava eventos, supervisionava backends nativos via `DECKY_PLUGIN_SOCKET`, baixava `remote_binary`, aplicava os limites de linha/fila/concorrência e registrava stdout/stderr.

### Comandos e resultado de base

```text
$ docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -8'
ok: check
...
listed=0 picked=683 executed=683 passed=681 failed=2 skipped=0 refused=0
```

Os 2 falhos de base são timeouts pré-existentes de `apps/controller` (`controller.backup and restore roundtrip over 10000 entries` e `controller.backup and restore stream a file larger than 64 MiB with bounded memory`, ambos com timeout de 30 s). Os 38 testes de `apps/daemon` passavam antes:

```text
listed=0 picked=38 executed=38 passed=38 failed=0 skipped=0 refused=0
```

Após adicionar o arquivo novo, `blood check` continua verde, os 38 testes de `apps/daemon` existentes continuam passando e os 8 testes novos falham (46 executados: 38 passam, 8 falham). A suíte completa fica com `picked=691 executed=691 passed=681 failed=10` (2 timeouts de base + 8 regressões novas intencionalmente vermelhas). `./tools/check-graph.sh` e `./tools/check-version.sh` passam (`43 pacotes`, versão `0.1.7`).

## 2. Evidência por sub-achado

### W3-2.1 — Eventos `decky.emit()` (`type: 2`) são descartados

**Código:**

- `hosts/python/zerodeck_py_host/decky_api.py:85-86` envia eventos no socket IPC como `{"type": 2, "event": ..., "args": [...]}`. O host Python está correto (e `hosts/python/tests/test_runner.py:140-202` cobre isso).
- `apps/daemon/worker.blood:501-555` (`parse_ipc_reply`) aceita exclusivamente `type == 1` e `id` não vazio (`:546-548`); qualquer outro tipo retorna `.None`.
- `apps/daemon/worker.blood:814-821`: `PluginWorker.poll` só empilha `parse_ipc_reply(line) is .Some(rep)`; uma linha `type: 2` válida é silenciosamente descartada como se fosse lixo.
- `PluginWorker` (`apps/daemon/worker.blood:72-85`) e `poll(): Vec<IpcReply>` não têm canal/campo de eventos.
- `apps/daemon/main.blood:223-251` (`poll_workers`) só processa `Vec<IpcReply>`; não há broadcast nem envio de evento para clientes WebSocket. O loop principal (`main.blood:617-662`) só trata mensagens recebidas dos clientes.
- `packages/contracts/wire.blood:25,132-136,188-197` já modela `WsMessage.Event` (`type: 5`) e `IPC_CODE_EVENT = 2`, mas o daemon não tem caminho que o use para eventos de worker.

**Rust (`origin/main`):**

- `crates/zerodeck-protocol/src/ipc.rs:13,142-203`: `PluginIpcFromWorker::Event { event, args }` é um tipo de primeira classe.
- `crates/zerodeck-plugin-host/src/supervisor.rs:74,157,1780-1786`: eventos são enviados ao `broadcast::Sender<PluginEvent>`.
- `crates/zerodeck-server/src/ws/socket.rs:28-38,144-151`: clientes WS recebem `WsServerMessage::Event { event: "loader/plugin_event", args: [{plugin,event,args}] }`, com `zerodeck/resync` em caso de lag.
- Contrato documentado em `docs/architecture/wire-protocol.md:88-90`.

**Teste novo:** `apps/daemon/worker_validation_tests.blood:241`
`W3-2.1 decky.emit type 2 events reach WebSocket clients as loader/plugin_event`
Plugin Python real chama `await decky.emit("tick", 42)`, sobe worker real e conexão WS real; o teste exige receber a resposta e um frame WS `type: 5` com `loader/plugin_event`, `plugin`, `event: "tick"` e o argumento `42`.

**Saída real antes da correção:**

```text
daemon.W3-2.1 decky.emit type 2 events reach WebSocket clients as loader/plugin_event (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.1 decky.emit type 2 events reach WebSocket clients as loader/plugin_event#b137176947e1 (apps/daemon/worker_validation_tests.blood:335)
decky.emit type 2 event was not broadcast as WS type 5; frames= || {"type":1,"id":1,"result":"ok"}
```

**Veredito: CONFIRMADO (P1).** O único frame que chega ao cliente é o `REPLY` da chamada; o evento `type: 2` foi lido e descartado. Não é lacuna pré-existente do Rust.

---

### W3-2.3 — Backend nativo de plugin não executa no runtime real

**Código:**

- `apps/daemon/worker.blood:134-140,217-225,253-285`: o manifesto reconhece `backend`, valida sintaxe via `plugins.validate_manifest_backend_syntax`, marca `has_native_backend` e `passive = false` mesmo sem `main.py`.
- `apps/daemon/worker.blood:595-637`: `spawn_plugin_worker` **sempre** cria `processes.SpawnRequest.new(cfg.python_bin)` com `-m zerodeck_py_host --entrypoint <plugin.entrypoint> ... --fd ...`. Não existe ramo para `plugin.backend`, `DECKY_PLUGIN_SOCKET`, listener Unix, `accept` nem verificação de uid do peer.
- `apps/daemon/worker.blood:90,219-225` também não chama `plugins.validate_manifest_backend` (a validação de cadeia `FileFact`/executável em `packages/runtime/plugins/policy.blood:146` não é usada por nenhum código de produção).
- `apps/daemon/main.blood:517-531`: no boot, o laço de spawn só roda `if !eff_cfg.safe_mode && python_host_ready`; sem host Python, nem tenta iniciar backend nativo. Já `apps/daemon/plugin_reconcile.blood:42-47` diz que backends nativos dispensam o host Python e chama o mesmo `spawn_plugin_worker`, que ainda inicia Python.
- `apps/daemon/worker.blood:609-613` passa `plugin.entrypoint` (`<dir>/main.py`); o Python host falha ao abrir `main.py` inexistente.

**Rust (`origin/main`):**

- `crates/zerodeck-plugin-host/src/supervisor.rs:1220,1257-1335`: `spawn_worker_process` escolhe `spawn_native_worker` quando `spec.backend.is_some()`; escuta Unix socket, aceita conexão verificando `peer_cred().uid()`, observa o processo vivo por 250 ms.
- `crates/zerodeck-plugin-host/src/supervisor.rs:1552-1570`: `build_native_command` exporta `DECKY_PLUGIN_SOCKET` (`:1558`), usa cwd do plugin e isola o processo.
- `docs/architecture/adr/0007-native-plugin-backends.md`.

**Teste novo:** `apps/daemon/worker_validation_tests.blood:347`
`W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py`
Cria plugin com `plugin.json` `backend: "bin/backend"` e sem `main.py`; o binário nativo é um script Python que conecta em `$DECKY_PLUGIN_SOCKET` e responde ao protocolo JSON-line (`type: 0` → `type: 1`). O teste chama `spawn_plugin_worker`, envia `ping` via `enqueue_call` e exige resposta com `backend: native`.

**Saída real antes da correção:**

```text
daemon.W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.3 manifest backend executes native binary over DECKY_PLUGIN_SOCKET without main.py#6314041079e1 (apps/daemon/worker_validation_tests.blood:382)
native backend plugin did not start (Python host was spawned instead): FileNotFoundError: [Errno 2] No such file or directory: '/var/tmp/.zc-w3-native.blood-tmp-26-1283342898645863196/plugins/native-probe/main.py'
```

**Veredito: CONFIRMADO (P1).** O manifesto é aceito como não-passivo, mas o runtime lança o host Python com `main.py` ausente e falha. Não é lacuna pré-existente do Rust.

---

### W3-3.x — `remote_binary` reconhecido no manifesto, sem download/instalação real

**Código:**

- `apps/daemon/worker.blood:164-199`: `parse_package_fields` apenas conta `items.len()` em `remote_binaries: u64` e devolve esse número; não valida nem conserva `name`, `url`, `sha256hash`.
- `apps/daemon/worker.blood:230-246`: `parse_package_fields` é chamado, `let (v, lt, remotes)` captura `remotes`, mas `remotes` nunca é usado; `DiscoveredPlugin` (`:10-34`) não tem campo de `remote_binary`.
- `apps/daemon/plugin_runtime.blood:793-826,925-968`: `install_plugin_managed` extrai o arquivo, descobre o plugin, valida nome/versão e passa direto ao journal/swap/confirmação; não há leitura de `package.json`, download HTTP, verificação SHA-256 nem escrita em `bin/<name>`.
- `packages/runtime/plugins/install.blood:653-657` (`validate_single_filename`) existe apenas como função pura e não é chamada pelo instalador de `apps/daemon`.
- Também não há rejeição de arquivo offline com `remote_binary` (no Rust `stage_local_archive` recusa em `installer.rs:403-418`).

**Rust (`origin/main`):**

- `crates/zerodeck-core/src/installer.rs:337-385`: `prepare_staged_plugin` chama `stage_remote_binaries` quando `package.remote_binary` não está vazio.
- `crates/zerodeck-core/src/installer.rs:1699-1775`: valida nome em `bin/`, aplica política de URL, exige SHA-256 fail-closed, baixa com limite de 256 MiB, verifica digest e escreve executável `0755` dentro do path jail.
- `docs/architecture/wire-protocol.md:78,281,286`.

**Teste novo:** `apps/daemon/worker_validation_tests.blood:408`
`W3-3 remote_binary package.json entry is downloaded to bin/ with 0755 and verified bytes`
Cria ZIP com `package.json` contendo `remote_binary: [{"name":"helper","url":"http://127.0.0.1:<port>/helper.bin","sha256hash":"<digest>"}]`, sobe servidor HTTP loopback e chama `install_plugin_managed`. Exige que `<plugin>/bin/helper` exista, tenha os bytes servidos e modo `0755`.

**Saída real antes da correção:**

```text
daemon.W3-3 remote_binary package.json entry is downloaded to bin/ with 0755 and verified bytes (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-3 remote_binary package.json entry is downloaded to bin/ with 0755 and verified bytes#7dde68002acd (apps/daemon/worker_validation_tests.blood:490)
remote_binary was not downloaded/staged at /var/tmp/.zc-w3-remotebin.blood-tmp-39-1418692116947253596/plugins/RemoteBin/bin/helper
```

**Veredito: CONFIRMADO (P1).** A instalação completa com sucesso apesar de não baixar nem instalar o binário declarado; o campo é apenas contado no parser e descartado. Não é lacuna pré-existente do Rust.

---

### W3-2.8 — Limites de memória/IPC e concorrência não aplicados no worker

**Código:**

- `apps/daemon/worker.blood:752-773`: `enqueue_call` monta a linha e faz `w.tx_buf.push_str(line)` sem checar tamanho da linha (4 MiB), orçamento de bytes enfileirados (8 MiB) ou número de chamadas concorrentes por plugin (16).
- `apps/daemon/worker.blood:797-813`: `poll` lê em loop `recv_upto(..., 65536)` até `.WouldBlock`, sem limite acumulado em `w.rx_buf`; só depois (`:814-821`) processa linhas. Fluxo contínuo ou linha sem `\n` cresce `rx_buf` sem teto.
- `apps/daemon/worker.blood:486-499`: `pop_line` não impõe tamanho máximo de linha; `parse_ipc_reply` (`:501-505`) faz parse DOM completo de linhas arbitrariamente grandes.
- `packages/contracts/limits.blood:36-44` já declara `WORKER_MAX_CONCURRENT_CALLS=16`, `WORKER_MAX_QUEUED_CALL_BYTES=8388608` e `WORKER_MAX_IPC_LINE_BYTES=4194304`, mas nenhum é usado por `apps/daemon`; `packages/runtime/plugins/lifecycle.blood:576-620` (`check_call_allowed`) também não é chamado pelo despacho (`apps/daemon/main.blood:96-133` faz apenas checagens manuais).

**Rust (`origin/main`):**

- `crates/zerodeck-plugin-host/src/supervisor.rs:30,90,107,463,634-675,1666,1744,1814-1849`: linha máxima de 4 MiB (`FrameTooLarge`), `max_concurrent_calls=16`, orçamento de 8 MiB de bytes enfileirados (`QueuedBytes`) e leitura limitada por linha.
- Também há deadline de chamada de 60 s (`SupervisorConfig::call_timeout`, `supervisor.rs:103`), ausente no runtime Blood.

**Testes novos** (`apps/daemon/worker_validation_tests.blood`):

1. `:520` `W3-2.8 unterminated >4MiB worker stream is bounded and kills the worker` — socketpair falso envia >4,4 MiB sem `\n`; espera worker morto ou `rx_buf <= 4 MiB`.
2. `:598` `W3-2.8 complete IPC line larger than 4MiB is rejected instead of parsed as a reply` — linha JSON `type: 1` completa com >4 MiB de payload; espera zero replies e memória limitada.
3. `:689` `W3-2.8 enqueue_call refuses a single IPC call line larger than 4MiB` — espera `enqueue_call` recusar chamada >4 MiB.
4. `:748` `W3-2.8 enqueue_call bounds queued caller IPC bytes to 8MiB per plugin` — 12 chamadas de 1 MiB com peer que não lê; espera recusa antes de exceder 8 MiB enfileirados.

**Saída real antes da correção (trechos reais):**

```text
daemon.W3-2.8 unterminated >4MiB worker stream is bounded and kills the worker (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.8 unterminated >4MiB worker stream is bounded and kills the worker#b7c37d6c1716 (apps/daemon/worker_validation_tests.blood:591)
unterminated stream was buffered without the 4 MiB cap: sent=4456448 rx_buf=4456448 dead=false

daemon.W3-2.8 complete IPC line larger than 4MiB is rejected instead of parsed as a reply (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.8 complete IPC line larger than 4MiB is rejected instead of parsed as a reply#05ecff97d1e2 (apps/daemon/worker_validation_tests.blood:679)
an IPC line larger than 4 MiB was accepted as 1 reply(ies)

daemon.W3-2.8 enqueue_call refuses a single IPC call line larger than 4MiB (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.8 enqueue_call refuses a single IPC call line larger than 4MiB#60bc35a5cd81 (apps/daemon/worker_validation_tests.blood:742)
enqueue_call accepted an IPC call line larger than 4 MiB (tx_buf=4200050)

daemon.W3-2.8 enqueue_call bounds queued caller IPC bytes to 8MiB per plugin (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.8 enqueue_call bounds queued caller IPC bytes to 8MiB per plugin#686a591ffe74 (apps/daemon/worker_validation_tests.blood:809)
enqueue_call accepted 12 x 1 MiB without enforcing the 8 MiB queued-byte budget (tx_buf=12000638)
```

**Veredito: CONFIRMADO (P1).** Os quatro limites (linha recebida, linha enviada, orçamento de fila) foram reproduzidos com números reais; o limite de concorrência de 16 chamadas por plugin também está ausente por inspeção (nenhum contador é mantido em `PluginWorker`/`CallCoordinator` e `PLUGIN_MAX_CONCURRENT_CALLS` não é referenciado fora de `packages/contracts`/`packages/runtime/plugins`). Não é lacuna pré-existente do Rust.

---

### W3-3.x (P2) — stdout/stderr dos plugins drenados e descartados

**Código:**

- `apps/daemon/worker.blood:781-786`: `poll` zera `w.scratch`, lê até 4096 bytes de `out_fd`, zera de novo e lê `err_fd`; o conteúdo nunca é convertido em texto, logado, armazenado ou enviado a lugar algum. Em `stop` (`:825-850`) os pipes são apenas fechados.

**Rust (`origin/main`):**

- `crates/zerodeck-plugin-host/src/supervisor.rs:31,1655-1660,1852-1925`: `spawn_log_reader` lê linhas truncadas em 16 KiB e registra com `tracing` (`info!` para stdout, `warn!` para stderr), com nome do plugin e `stream`; linhas vazias são ignoradas e truncadas recebem sufixo.

**Teste novo:** `apps/daemon/worker_validation_tests.blood:818`
`W3-3.x raw plugin stdout/stderr lines are logged instead of drained and discarded`
Plugin Python real escreve `W3-STDOUT-MARKER` e `W3-STDERR-MARKER` com flush; o teste usa `std.sys.Stdio.Capture` e também varre `${root}/logs/log-probe/`; exige que ambos os marcadores apareçam em algum destino de log observável (stderr/stdout capturado ou arquivo de log do plugin).

**Saída real antes da correção:**

```text
daemon.W3-3.x raw plugin stdout/stderr lines are logged instead of drained and discarded (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-3.x raw plugin stdout/stderr lines are logged instead of drained and discarded#b745139b9f01 (apps/daemon/worker_validation_tests.blood:865)
plugin stdout/stderr were discarded: stdout_logged=false stderr_logged=false captured_err_len=0
```

**Veredito: CONFIRMADO (P2).** Nenhum destino (captura de stderr/stdout do daemon ou arquivo em `DECKY_PLUGIN_LOG_DIR`) recebeu os marcadores. O logger Python em `hosts/python/zerodeck_py_host/decky_api.py:39-74` grava apenas chamadas feitas via `decky.logger`; `print`/`sys.stdout`/`sys.stderr` crus vão para os pipes que `worker.blood` descarta.

## 3. Testes existentes que mascaram ou afirmam o comportamento

Nenhum teste existente afirma diretamente que eventos são descartados, que stdout é jogado fora, que `remote_binary` é ignorado ou que backend nativo não roda. Porém há testes verdes em camadas puras que passam a falsa impressão de que o suporte está completo e podem esconder as lacunas durante revisão:

- `packages/runtime/plugins/plugins_tests.blood:393-462` (`preflight refuses root plugin on unprivileged daemon, native+root, and missing python host for python only`): afirma que um plugin nativo é permitido sem host Python. A política pura está correta, mas o runtime (`spawn_plugin_worker`) sempre tenta Python; o teste não exercita o runtime.
- `packages/runtime/plugins/plugins_tests.blood:479-495` (`bounded call admission, ...`): afirma que `check_call_allowed` rejeita `MAX_IPC_LINE_BYTES + 1`. A função pura nunca é chamada pelo daemon/worker (`apps/daemon/main.blood`, `apps/daemon/worker.blood`), então o limite não existe em produção.
- `packages/runtime/plugins/plugins_tests.blood:247-267`: testa `validate_single_filename` para `remote_binary`, mas `apps/daemon/plugin_runtime.blood` não a invoca e não há fluxo de `remote_binary`.
- `packages/contracts/contracts_tests.blood:390-395`: testa `PackageManifest` apenas com `remote_binary: []`, sem cobrir a desserialização/instalação real de entradas não vazias.
- `hosts/python/tests/test_runner.py:140-202` (`test_api_version_1_positional_args_and_emit_event`): confirma que o host Python produz `{"type": 2, ...}` para `emit_sink`; está correto no lado Python, mas o teste não atravessa o daemon, onde o evento é descartado.
- `apps/daemon/daemon_tests.blood:335-401` cobre apenas o probe de import do host Python (`stdout`/`stderr` do probe), não o log de stdout/stderr de plugins em execução; `apps/daemon/vertical_slice_tests.blood` exercita somente o caminho feliz de plugin Python (`ci-echo`) com chamadas normais.

## 4. Riscos que a revisão não viu

1. **Boot de backend nativo continua bloqueado mesmo depois de corrigir `spawn_plugin_worker`.** `apps/daemon/main.blood:517` só entra no laço de spawn se `python_host_ready`; um backend nativo válido em um host sem Python será marcado como não iniciado no boot, contrariando `plugin_should_run` (`apps/daemon/plugin_reconcile.blood:47`) e o preflight (`plugins_tests.blood:433-462`). A correção precisa ajustar o gate de boot e o reconcile juntos.
2. **Validação de backend nativo está incompleta fora do parser.** `apps/daemon/worker.blood:217-225` só chama `validate_manifest_backend_syntax`; `plugins.validate_manifest_backend` (cadeia de componentes, recusa de symlink, executável `0755`, dono) em `packages/runtime/plugins/policy.blood:146` não é usado por produção. Também não existe implementação dos requisitos de socket do ADR 0007: diretório `0711` root-owned fora da árvore do plugin, socket `0600`, peer UID verificado, remoção de socket stale sem seguir symlink, e janela de readiness sem `StartupProbe`. Um caminho nativo ingênuo pode violar os invariantes de isolamento de privilégio já presentes no Rust (`supervisor.rs:1264-1335,1470-1560`).
3. **Eventos `loader/plugins_changed`, `zerodeck/plugin_reloaded`, `zerodeck/frontend_reloaded` e `zerodeck/resync` também estão ausentes no daemon Blood.** A busca em `apps/daemon` não encontra nenhum emissor de eventos WS `type: 5` (só o teste novo referencia `loader/plugin_event`). `docs/architecture/wire-protocol.md:79-90` exige todos esses eventos, incluindo `zerodeck/resync` com snapshot de inventário quando um cliente WS atrasa no broadcast de eventos de plugin. Corrigir só `parse_ipc_reply`/`loader/plugin_event` sem o barramento de eventos e o resync deixa a compatibilidade parcial.
4. **O loop de recepção pode travar o loop principal, não só consumir memória.** `apps/daemon/worker.blood:797-813` lê até `.WouldBlock` dentro de `poll`; um plugin que escreve continuamente mais rápido que o daemon consegue manter o loop de leitura ativo sem retornar ao `main` (WS/HTTP/CEF param de ser atendidos). O mesmo vale para `send_all_nonblock` com `tx_buf` sem teto e para `spawn_plugin_worker` síncrono: o probe de startup tem até 10 s (`STARTUP_PROBE_TIMEOUT_NS`) e bloqueia o loop principal, que chama `reconcile_plugin_workers` a cada iteração (`main.blood:660`); N plugins lentos podem somar N×10 s de indisponibilidade.
5. **Deadline de chamada de 60 s não existe no daemon Blood.** `packages/contracts/limits.blood:52` e `packages/runtime/plugins/lifecycle.blood:32` definem `RPC_TIMEOUT_SECS=60`/`RPC_TIMEOUT_NS`, mas `apps/daemon` não tem varredura de deadline para `coord.pending` nem associa timeout a `PendingCall`. Uma chamada a um plugin que nunca responde fica pendente indefinidamente (mesmo depois de corrigir line/fila), e o chamador WS não recebe `CallTimeoutError`. O `ReplayCache` só aplica deadline à admissão/espera de permit, não ao tempo de execução no worker.
6. **`remote_binary` precisa nascer com a política de segurança completa, não só um download.** O Rust exige política SSRF de URL (`validate_url`), SHA-256 fail-closed sem `developer.allow_unverified_installs`, limite de 256 MiB (`max_remote_binary_bytes`), jail de `bin/` sem symlink, modo `0755` (nunca `0777`) e recusa de arquivos offline com `remote_binary` (`installer.rs:403-418,1699-1775`). O instalador Blood atual não tem nenhum desses pontos para `remote_binary` e ainda confirma o journal imediatamente após o swap (`plugin_runtime.blood:925-968`), sem aguardar backend pronto; um patch que apenas baixe arquivos pode abrir SSRF/path traversal/execução de binário não verificado. O parser `parse_package_fields` também aceita qualquer array sem validar elementos (`worker.blood:189-194`).
7. **Logs de plugin: além de descartar, há riscos de bloqueio e perda.** `poll` drena apenas 4096 bytes por tick de 5 ms por stream (~0,8 MiB/s), então um plugin que escreve muito em stdout/stderr pode encher o pipe e bloquear entre ticks; `poll` retorna cedo quando `w.dead` (`worker.blood:778-780`) sem drenar o restante dos pipes, perdendo logs de saída/panic; e `stop` fecha os pipes antes de aguardar o processo (`:826-850`). A correção de log deve limitar/truncar linhas como o Rust (`MAX_LOG_LINE_BYTES=16 KiB`) e decidir um destino estruturado (stderr do daemon/journald ou arquivo de log do plugin) sem log injection.
8. **`parse_ipc_reply` não valida campos obrigatórios como o Rust.** Em `worker.blood:501-555`, ausência de `type`, `success` malformado, `res` ausente ou `error` não-objeto viram defaults silenciosos (`success=false`, `error_name="PluginFailedError"`), diferentemente de `PluginIpcFromWorker::from_json_str` (`crates/zerodeck-protocol/src/ipc.rs:161-203`) que exige `id`/`success`/`event`/`args` e classifica mensagens malformadas. Ao adicionar `type: 2`, convém trocar o parser ad-hoc por uma decodificação tipada com os limites de linha, para não transformar linhas malformadas em eventos ou replies fabricados.

## 5. Arquivos criados/alterados

- `apps/daemon/worker_validation_tests.blood` (novo): 8 testes de regressão e helpers locais (`WvClient`, `wv_*`). Não foi necessário alterar `package.blood`: `*_tests.blood` é descoberto automaticamente pelo formato do workspace.
- `notes/validation-w3-worker.md` (este arquivo).

Nenhum arquivo de produção foi modificado. Não foi feito push.
