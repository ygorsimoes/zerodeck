# Validação independente — Achados 13, 14 e Seção 6 (compatibilidade Decky)

## Escopo e método

- Commit-base validado: `13fa000` (`feat(tui): add ratatui terminal dashboard and port release scripts to Rust (#117)`).
- Nenhum código de produção foi alterado. Foram adicionados somente testes de regressão e este relatório.
- Todos os comandos de execução rodaram em Docker (`docker compose --profile dev run --rm --no-deps dev ...`), usando a imagem `zerodeck-dev:local` e o toolchain fixado (Rust `1.100.0`, Node `26.13.1`, pnpm `12.29.0`). Nada foi executado com `cargo`/`npm`/`pnpm`/`pip` do host.
- Os testes de regressão codificam o comportamento corrigido e **falham de propósito no estado atual**; as falhas abaixo são a evidência dos achados. Os novos testes passam em `rustfmt --check`, `cargo clippy -- -D warnings` (nos targets de teste), `biome check` e `tsc --noEmit`.
- Testes criados:
  - `frontend/tests/validation-find13-timeouts.test.ts`
  - `frontend/tests/validation-find6-compat.test.ts`
  - `crates/zerodeck-server/tests/validation_find13_events.rs`
  - `crates/zerodeckd/tests/validation_find13_shutdown.rs`
  - `crates/zerodeck-updater/tests/validation_find14_dashboard.rs`

### Resumo dos vereditos

| Achado | Sub-achado | Veredito |
|---|---|---|
| 13 | Prazos do frontend (30 s RPC, 10 min instalação) vs daemon (60 s, 30 min) | **CONFIRMADO** |
| 13 | Eventos de inventário/plugin perdidos em `RecvError::Lagged` (só registra aviso) | **CONFIRMADO** (com nuance: snapshot final de `PluginsChanged` tende a convergir; transições intermediárias e eventos não-snapshot somem) |
| 13 | Orçamento de desligamento excede `TimeoutStopSec=15` do systemd | **CONFIRMADO** (orçamento estático 20 s; execução real 24,81 s) |
| 14 | Dashboard espera status+doctor+logs antes da primeira pintura | **CONFIRMADO** (17,3 ms sem atraso vs 770,5 ms com 250 ms/consulta) |
| 6 | `routerHook` guarda rotas/patches localmente sem aplicar ao roteador Steam | **CONFIRMADO** (lacuna já marcada como “Not yet” na matriz) |
| 6 | Finders DFL devolvem vazio/undefined e `isKnownDflExport` os classifica como conhecidos | **CONFIRMADO** |
| 6 | `qam-qa.md` diz Playwright manual/fora do CI, mas CI e `justfile` executam 8 testes | **CONFIRMADO** (8 testes executados de fato em Docker: 8 passed) |
| 6 | Validação física no Steam Deck / Steam real | **NÃO EXECUTÁVEL neste ambiente** (sem aparelho/Steam real; a própria matriz marca verificação física como pendente) |

---

## Achado 13 (P1) — prazos, eventos perdidos e desligamento

### 13.1 Prazos do frontend menores que o daemon — CONFIRMADO

Código:

- `frontend/src/wsrouter.ts:332` — `const DEFAULT_CALL_TIMEOUT_MS = 30_000;`
- `frontend/src/wsrouter.ts:335` — `const DEFAULT_ADMIN_CALL_TIMEOUT_MS = 600_000;`
- `frontend/src/wsrouter.ts:339-342` — `loader/install_plugin`, `utilities/install_plugin` e `loader/uninstall_plugin` usam `DEFAULT_ADMIN_CALL_TIMEOUT_MS` (10 min).
- `crates/zerodeck-server/src/state.rs:112-113` — `rpc_timeout: Duration::from_secs(60)` e `install_timeout: Duration::from_mins(30)` (30 min).
- `crates/zerodeck-server/src/ws/socket.rs:261-271` — instalação/desinstalação usam `install_timeout`; as demais rotas usam `rpc_timeout` (com exceções explícitas de 180 s para `system/check` e 120 s para `system/plan`).
- `frontend/src/wsrouter.ts:883-899` — ao estourar o prazo depois de enviado, o frontend rejeita com `IndeterminateOutcomeError`, sem cancelar o trabalho já iniciado no daemon.

Teste de regressão: `frontend/tests/validation-find13-timeouts.test.ts` (lê os padrões do daemon em `state.rs`, captura o timeout realmente agendado por `WSRouter` para uma rota de plugin e para instalação).

Comando:

```sh
docker compose --profile dev run --rm --no-deps -T dev bash -c \
  'node --test frontend/tests/validation-find13-timeouts.test.ts'
```

Saída real (recorte):

```text
✖ frontend call deadlines do not undercut the daemon rpc and install budgets
  AssertionError [ERR_ASSERTION]: plugin RPC: frontend aborts after 30000 ms, daemon allows 60000 ms
  install/uninstall: frontend aborts after 600000 ms, daemon allows 1800000 ms
ℹ tests 1
ℹ pass 0
ℹ fail 1
```

Veredito: **CONFIRMADO**. Um método de plugin que leve entre 30 s e 60 s é abortado no cliente com `IndeterminateOutcomeError` enquanto o daemon ainda permite a execução; o mesmo vale para instalação/desinstalação entre 10 min e 30 min. Risco adicional: a tabela do frontend também usa `15_000` (`system/status`, `system/operation`, `cef/confirm`), `10_000` (`cef/heartbeat`) e `30_000` (`system/apply`, `system/cancel`) contra `rpc_timeout` de 60 s no daemon fora das rotas especiais — outras rotas ficam abaixo do orçamento do servidor.

### 13.2 Eventos perdidos no lag do broadcast — CONFIRMADO

Código:

- `crates/zerodeck-server/src/ws/socket.rs:51-83` — `recv_loader_event` faz loop em `receiver.recv().await`; em `Err(RecvError::Lagged(skipped))` (linhas 75-77) apenas executa `warn!` e continua, sem resync, sem reenvio e sem aviso ao cliente. Todos os eventos pulados pelo `broadcast` são descartados.
- `crates/zerodeck-server/src/ws/socket.rs:24-49` — `recv_plugin_event` tem o mesmo padrão para `loader/plugin_event` (linhas 40-42).
- `crates/zerodeck-server/src/ws/socket.rs:133-138` — o socket só chama `recv_loader_event` novamente depois que `socket.send(...).await` termina; se o cliente para de ler, o `send` bloqueia e o receiver do broadcast continua acumulando atraso.
- `crates/zerodeck-core/src/manager.rs:256` — capacidade do canal `broadcast::channel(256)`; `crates/zerodeck-core/src/manager.rs:1062-1064` delega o desligamento ao supervisor.
- Contraste: o watcher em `crates/zerodeck-core/src/watcher.rs:359-367` trata `Lagged` ressincronizando estado; o loop WebSocket não faz equivalente.

Teste de regressão: `crates/zerodeck-server/tests/validation_find13_events.rs` — sobe `AppState` com `PluginManager` real, conecta um cliente WebSocket com `SO_RCVBUF` pequeno e sem ler, emite 400 `LoaderEvent::PluginsChanged` alternando a ordem de dois plugins (um com versão grande para encher o buffer TCP), depois drena as mensagens e compara enviados x recebidos.

Comando:

```sh
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeck-server --test validation_find13_events -- --nocapture'
```

Saída real:

```text
running 1 test
loader events: sent=400 received=273 missing=127 max_text_len=60315 total_text_len=16465995
thread 'lagged_websocket_client_receives_every_inventory_event' panicked at
crates/zerodeck-server/tests/validation_find13_events.rs:157:5:
assertion `left == right` failed: lagged client lost 127 of 400 loader/plugins_changed events (received 273)
  left: 273
 right: 400
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.38s
```

Veredito: **CONFIRMADO**. O cliente perdeu 127 de 400 eventos de inventário. Nuance importante: `PluginsChanged` carrega a lista completa, então o último snapshot retido no anel tende a convergir para o estado final; porém transições intermediárias e eventos não-snapshot (`zerodeck/plugin_reloaded`, `zerodeck/frontend_reloaded`) podem ser perdidos sem qualquer mecanismo de recuperação no protocolo WebSocket, e `recv_plugin_event` tem o mesmo descarte para eventos de plugin.

### 13.3 Desligamento ultrapassa `TimeoutStopSec=15` — CONFIRMADO

Código:

- `crates/zerodeckd/src/main.rs:757-769` — sequência no shutdown: `state.begin_shutdown()`, `wait_for_tasks(5 s)`, `wait_for_operations(10 s)`, depois `cef_runtime.handle.shutdown()`, `watcher.stop()` e só então `manager.shutdown_all()` (workers). O resultado de `wait_for_tasks` é ignorado; se `wait_for_operations` estourar, apenas registra `warn!`.
- `crates/zerodeck-plugin-host/src/supervisor.rs:104-106` — `SupervisorConfig::default()` tem `shutdown_timeout: Duration::from_secs(5)`; `supervisor.rs:319-337` (`shutdown_all`) espera os shutdowns dos workers; `supervisor.rs:1162-1186` (`terminate_worker`) envia `SIGKILL` após o grace de 5 s.
- `deploy/systemd/zerodeck.service:25` — `TimeoutStopSec=15` com comentário nas linhas 22-23 dizendo que o daemon descarrega workers dentro desse prazo.

Testes de regressão: `crates/zerodeckd/tests/validation_find13_shutdown.rs`:

1. teste estático que lê `main.rs`, o unit systemd e `SupervisorConfig::default()` e soma o orçamento;
2. teste de execução real que sobe `zerodeckd`, inicia um método de plugin bloqueado (`Hung.sleep`), inicia uma instalação local cujo worker fica preso em `_migration`, envia `SIGTERM` e mede o tempo até o processo terminar.

Comando:

```sh
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeckd --test validation_find13_shutdown -- --nocapture --test-threads=1'
```

Saída real (recorte):

```text
test daemon_shutdown_budget_fits_within_systemd_timeout_stop_sec ...
systemd TimeoutStopSec=15s is smaller than the daemon shutdown budget 20s
(wait_for_tasks=5s + wait_for_operations=10s + worker shutdown_timeout=5s);
CEF/watcher/worker shutdown starts only after both waits

test sigterm_shutdown_completes_within_systemd_timeout_stop_sec ...
daemon SIGTERM shutdown took 24.81s (status=Some(ExitStatus(unix_wait_status(0)))); log tail:
WARN daemon shutting down with active plugin administrative operations still running
WARN plugin worker ignored graceful shutdown; sending SIGKILL plugin=MigrateHang
WARN plugin worker ignored graceful shutdown; sending SIGKILL plugin=Hung
daemon shutdown took 24.81s, exceeding systemd TimeoutStopSec=15s

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 25.48s
```

Veredito: **CONFIRMADO**. O orçamento nominal já soma `5 + 10 + 5 = 20 s > 15 s`; na execução real o daemon levou **24,81 s** (os dois `SIGKILL` de worker ocorreram com 5 s de intervalo, às 17:05:28.13 e 17:05:33.13, após o aviso de operação ativa ainda em curso em 17:05:23.43). Em systemd real, o `SIGKILL` do cgroup em 15 s mataria o daemon antes do `_unload` gracioso e do fechamento de CEF/watcher.

---

## Achado 14 (P2) — dashboard espera diagnóstico antes de desenhar — CONFIRMADO

Código:

- `crates/zerodeck-tui/src/run.rs:135-158` — `backend.load(app)` é chamado na linha 141, **antes** de `Screen::enter()?` na linha 142 e antes do primeiro `current.draw(app, backend)?` na linha 150. `Screen::enter()` é quem ativa raw mode, entra na tela alternativa (`EnterAlternateScreen`) e oculta o cursor (`run.rs:80-89`).
- `crates/zerodeck-updater/src/bin/zerodeck.rs:597-705` — `ControllerBackend::load` (linhas 701-705) chama `load_status`, `load_doctor` e `load_logs` **em série**; cada um executa o controlador via `Command::output()` sem timeout (`read_output` linhas 608-620; doctor linhas 629-655; logs linhas 692-697), então o custo é a soma das três consultas.
- `crates/zerodeck-tui/src/run.rs:144-146` — refresh também chama `backend.load(app)` sincronamente entre frames.

Teste de regressão: `crates/zerodeck-updater/tests/validation_find14_dashboard.rs` — abre um PTY real (`python3` + `pty.openpty`), executa o binário `zerodeck dashboard` com um controlador simulado que adiciona 0 ms ou 250 ms em `status`, `doctor` e `logs`, mede o tempo até a primeira saída do terminal, conta entradas/saídas da tela alternativa (`ESC[?1049h/l`) e envia `q` para sair.

Comandos:

```sh
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeck-updater --test validation_find14_dashboard -- --nocapture'
```

Saída real:

```text
running 2 tests
dashboard delay=0ms metrics={"alt_enter":1,"alt_leave":1,"bytes":4075,"drew":true,"exit":0,"first_output_ms":17.3}
test dashboard_first_paint_is_immediate_without_controller_delay ... ok
dashboard delay=250ms metrics={"alt_enter":1,"alt_leave":1,"bytes":4075,"drew":true,"exit":0,"first_output_ms":770.5}
first paint waited 770.5 ms for serial status+doctor+logs queries (expected <250 ms);
metrics={"alt_enter":1,"alt_leave":1,"bytes":4075,"drew":true,"exit":0,"first_output_ms":770.5}
test dashboard_first_paint_does_not_wait_for_three_delayed_controller_queries ... FAILED
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.84s
```

Veredito: **CONFIRMADO**. Sem atraso a primeira saída veio em **17,3 ms** (o valor da revisão era ~9 ms; a diferença é custo de spawn do binário debug); com 250 ms por consulta a primeira saída atrasou para **770,5 ms** (≈ 3 × 250 ms + overhead, coerente com os ~766 ms da revisão). A transição da tela alternativa ocorreu uma vez na inicialização (`alt_enter=1`, `alt_leave=1`), como descrito. Riscos adicionais: o controlador não tem timeout em `Command::output()` — um controlador travado congela o dashboard antes da primeira pintura e em todo refresh; a coleta das três consultas em série soma a latência; ações e pedido de QAM também bloqueiam o loop (e ações/QAM derrubam e reentram a tela alternativa, `run.rs:168-205`, causando transições extras).

---

## Seção 6 — compatibilidade Decky e validação

### 6.1 `routerHook` guarda localmente sem aplicar ao roteador Steam — CONFIRMADO

Código:

- `frontend/src/decky/api.ts:162-192` — `createRouterHook()` cria `routes`, `patches` e `globals` em `Map`s locais; `addRoute`/`addPatch`/`addGlobalComponent` só escrevem nesses `Map`s; não há chamada a nenhum global, DOM, componente do Steam ou módulo Webpack; `waitForUnlock()` resolve imediatamente com comentário explícito de que o loader não patcheia o roteador do Steam (`api.ts:188-190`). O mesmo `createRouterHook()` é usado tanto em `createLoaderApi` (`api.ts:344`) quanto em `createLegacyPluginApi` (`api.ts:441`).
- Documentação já reconhece a lacuna: `docs/architecture/compatibility-matrix.md:33` (“routerHook route and patch application | ⛔ Not yet | Registrations are stored but not applied to Steam's router”) e `docs/architecture/plugin-frontend-abi.md:87-88`.

Teste de regressão: `frontend/tests/validation-find6-compat.test.ts`, caso `routerHook registrations are applied or rejected instead of silently discarded` — instrumenta um probe global e exige que `addRoute`/`addPatch`/`addGlobalComponent` ou lancem `UnsupportedFeatureError` ou produzam alguma integração observável; no estado atual retornam normalmente sem efeito.

Saída real (dentro do comando combinado abaixo):

```text
✖ routerHook registrations are applied or rejected instead of silently discarded
  AssertionError [ERR_ASSERTION]: addRoute/addPatch/addGlobalComponent returned normally
  without throwing UnsupportedFeatureError or installing an observable router integration
```

Veredito: **CONFIRMADO**, mas é uma limitação já documentada como “Not yet” na matriz. Para um plugin que dependa de `routerHook`, a chamada falha silenciosamente (sem erro nem diagnóstico de harness), diferente do fallback diagnóstico de exports PascalCase desconhecidos do DFL.

### 6.2 Finders DFL retornam vazios e ainda são classificados como conhecidos — CONFIRMADO

Código:

- `frontend/src/decky/dfl.ts:350-359` — `findModule`, `findModuleByExport`, `findModuleExport`, `findModuleChild`, `findScope`, `findVar` retornam `undefined`; `findAllModules` retorna `[]`; `createModuleMapping`/`createScopeMapping`/`createVarMapping` retornam `new Map()` novo (sem armazenamento).
- `frontend/src/decky/dfl.ts:362-365` — `isKnownDflExport(name)` é `Object.hasOwn(dflBase, name)`, logo retorna `true` para todos esses stubs, apesar de não implementarem resolução de módulos/escopos do Steam.
- Documentação reconhece a ausência de resolução: `docs/architecture/compatibility-matrix.md:32` e `docs/architecture/plugin-frontend-abi.md:106-114`.

Testes de regressão em `frontend/tests/validation-find6-compat.test.ts`:

- `DFL stubs are not classified as implemented known exports` — lista os 10 stubs e exige que `isKnownDflExport` seja `false`;
- `unimplemented DFL module and scope finders do not return Steam symbols` — exige que os finders não devolvam `undefined` para símbolos Steam.

Comando e saída real (dois casos, junto com os demais testes de `validation-find6-compat`):

```sh
docker compose --profile dev run --rm --no-deps -T dev bash -c \
  'node --test frontend/tests/validation-find6-compat.test.ts'
```

```text
✖ DFL stubs are not classified as implemented known exports
  AssertionError [ERR_ASSERTION]: stub finders classified as implemented DFL exports:
  findModule, findModuleByExport, findModuleExport, findModuleChild, findAllModules,
  findScope, findVar, createModuleMapping, createScopeMapping, createVarMapping
✖ unimplemented DFL module and scope finders do not return Steam symbols
  AssertionError [ERR_ASSERTION]: DFL finders returned undefined for Steam symbols:
  findModuleByExport, findScope, findModuleChild, findModuleExport, findVar
```

Veredito: **CONFIRMADO**. Nuance: no código atual `isKnownDflExport` só é referenciado por testes/documentação (não por um consumidor de runtime), mas a própria matriz o apresenta como contrato “✅ Tested” que separa exports implementados de diagnósticos; hoje ele produz falso-positivo para todos os finders stub.

### 6.3 Divergência documental: Playwright manual/fora do CI vs 8 testes no CI — CONFIRMADO

Código/configuração:

- `docs/architecture/qam-qa.md:118-121` — “Run the packaged Playwright suite manually against a daemon with `just browser-e2e` for `frontend/e2e/specs/qam-native.spec.ts`...” e “This suite is not part of the required CI checks.”
- `.github/workflows/ci.yml:4-5` — comentário do workflow: “Branch protection requires the `rust`, `deny`, `python`, `frontend` and `docker` checks”; `ci.yml:144` `name: docker`; `ci.yml:177` `just build-browser-harness`; `ci.yml:180-181` define `ZERODECK_RUNTIME_BROWSER: "1"` e `ZERODECK_RUNTIME_PLAYWRIGHT: "1"`; `ci.yml:188` chama `just check-runtime "ci-${{ github.run_number }}"`.
- `justfile:568-577` (`_check-runtime`, chamado por `check-runtime` em `justfile:382`): quando `ZERODECK_RUNTIME_BROWSER=1`, instala `ci-echo-ui`, sobe o daemon e roda `browser_gate`; quando `ZERODECK_RUNTIME_PLAYWRIGHT=1`, executa `ZERODECK_E2E_URL="${base}" pnpm --dir frontend exec playwright test` (`justfile:574-576`).
- `frontend/playwright.config.ts:11` — `testDir: './e2e/specs'`; são 3 specs: `panel.spec.ts` (5 testes), `qam-native.spec.ts` (2) e `qam-plugins.spec.ts` (1) = **8 testes**.
- `pnpm --dir frontend exec playwright test --list` dentro do container: `Total: 8 tests in 3 files`.

Teste de regressão: `frontend/tests/validation-find6-compat.test.ts`, caso `documentation matches the CI configuration for the packaged Playwright suite` — falha se a doc disser manual/fora do CI obrigatório e o CI/justfile ao mesmo tempo configurarem e executarem Playwright; também confirma a contagem 8.

Saída real do teste:

```text
✖ documentation matches the CI configuration for the packaged Playwright suite
  AssertionError [ERR_ASSERTION]: qam-qa.md says the Playwright suite is manual and not
  part of required CI, but the required docker job sets ZERODECK_RUNTIME_PLAYWRIGHT=1
  and justfile runs playwright test (8 tests in 3 spec files)
```

Além do teste, os 8 testes foram executados de fato em Docker (container `dev`, daemon `target/debug/zerodeckd` servindo bundle de produção + `harness.js`/`e2e.html` extraídos de `frontend/dist` e `frontend/dist-e2e`, plugin `ci-echo-ui`):

```sh
ZERODECK_E2E_URL="http://127.0.0.1:$port" pnpm --dir frontend exec playwright test \
  --reporter=list --output "$tmp/pw-results"
```

```text
Running 8 tests using 1 worker

  ✓  1 e2e/specs/panel.spec.ts:8:1 › the packaged panel mounts, calls the fixture backend and keeps one host (1.3s)
  ✓  2 e2e/specs/panel.spec.ts:33:1 › the packaged bootstrap mounts the panel (468ms)
  ✓  3 e2e/specs/panel.spec.ts:38:1 › the packaged bootstrap is what mounts the panel (265ms)
  ✓  4 e2e/specs/panel.spec.ts:55:1 › the daemon serves the packaged production bundle (132ms)
  ✓  5 e2e/specs/panel.spec.ts:64:1 › the packaged panel reconnects after socket loss without duplicate mounts (2.5s)
  ✓  6 e2e/specs/qam-native.spec.ts:7:1 › the packaged QAM keeps one host and opens exactly one panel (602ms)
  ✓  7 e2e/specs/qam-native.spec.ts:21:1 › the packaged native tab mounts, closes to a landing and reopens (806ms)
  ✓  8 e2e/specs/qam-plugins.spec.ts:4:1 › the packaged QAM opens a plugin and keeps the host after going back (576ms)

  8 passed (8.5s)
```

Veredito: **CONFIRMADO**. A divergência é documental/configuracional: `qam-qa.md` subestima o que o job obrigatório `docker` executa. Observação extra: o texto cita apenas `qam-native.spec.ts`, mas a receita `browser-e2e` e o CI rodam todos os 3 specs (8 testes), não só os 2 de `qam-native.spec.ts`.

### Validação no aparelho (Steam Deck/Steam real)

Não há aparelho Steam Deck nem cliente Steam real neste ambiente Docker; portanto a validação física não pôde ser executada. A matriz do próprio repositório (`docs/architecture/compatibility-matrix.md`, linhas 88-89) já registra “Physical Steam Deck / SteamOS behavior” como “⛔ Not yet” e “Physical Steam QAM verification is still pending”; a execução dos 8 testes Playwright usa o renderer Webpack falso de `?native=1` (`frontend/e2e/harness.ts`), o que valida o bundle e o ciclo do host, não o Steam real.

---

## Riscos adicionais não destacados pela revisão

1. **Outros prazos do frontend abaixo do daemon (Achado 13):** além de RPC (30 s) e instalação (10 min), `zerodeck/cef/confirm` (15 s), `zerodeck/cef/heartbeat` (10 s), `zerodeck/system/status` (15 s), `zerodeck/system/apply` (30 s), `zerodeck/system/cancel` (30 s) e `zerodeck/system/operation` (15 s) usam prazos menores que o `rpc_timeout` de 60 s do servidor; o comentário em `wsrouter.ts:345-346` afirma manter o prazo acima dos orçamentos, mas as rotas de sistema ficam abaixo do orçamento genérico.
2. **Eventos de plugin também somem (Achado 13):** `recv_plugin_event` (`socket.rs:40-42`) tem o mesmo descarte silencioso em `Lagged`, então `loader/plugin_event` também pode ser perdido, não só inventário. Em `PluginsChanged` o snapshot final ajuda a convergir, mas `PluginReloaded`/`FrontendReloaded` (hot reload de debug) não têm snapshot de recuperação no WS.
3. **Shutdown sem prazo total e com resultado ignorado (Achado 13):** `wait_for_tasks(5 s)` tem retorno descartado; se `wait_for_operations(10 s)` estourar, o daemon prossegue para CEF/watcher/workers sem um deadline global. No teste real, os dois `SIGKILL` de worker ocorreram em janelas de 5 s separadas (24,81 s no total), mostrando que a liberação de worker pode ficar atrás de lock/cancelamento da operação de instalação. Além disso, `watcher.stop()` e `cef_runtime.handle.shutdown()` não têm timeout próprio no caminho de `main.rs:757-769`.
4. **Controlador do dashboard sem timeout e bloqueio em toda interação (Achado 14):** `load_status`/`load_doctor`/`load_logs` usam `Command::output()` sem timeout; um controlador travado bloqueia a primeira pintura e cada refresh indefinidamente. O mesmo `backend.load` roda sincronamente no loop (`run.rs:144-146`), e `run.rs:168-205` bloqueia o terminal durante ações/QAM e derruba/reentra a tela alternativa, causando transições adicionais e flicker fora do cenário medido.
5. **Classificação DFL sem consumidor ainda (Seção 6):** `isKnownDflExport` hoje não é usado pelo runtime de carregamento (só testes/docs); o falso-positivo é uma dívida de contrato/ferramenta que pode mascarar plugins que dependem de módulos Steam se o harness estrito passar a confiar nele. Os finders retornam silenciosamente `undefined`/`[]` sem lançar erro diagnóstico equivalente ao dos componentes PascalCase desconhecidos.
6. **`routerHook` silencioso (Seção 6):** a documentação diz que plugins que precisam de rotas “devem ser reportados pelo strict harness”, mas registrar rota/patch/global não gera erro nem diagnóstico; o plugin acredita que a rota foi instalada. A lacuna está na matriz, porém não há `UnsupportedFeatureError` como em outras features ausentes.
7. **Doc de QA ainda desatualizada em detalhe de alcance (Seção 6):** `qam-qa.md:118-120` cita `qam-native.spec.ts`, mas `just browser-e2e` (`justfile:208`) e `_check-runtime` (`justfile:575`) rodam a suíte inteira (3 arquivos, 8 testes). Corrigir apenas “not part of required CI” deixaria a referência ao escopo da suíte ainda incompleta.

---

## Reprodutibilidade resumida

```sh
# Frontend (5 casos, 5 falhas esperadas no estado atual)
docker compose --profile dev run --rm --no-deps -T dev bash -c \
  'node --test frontend/tests/validation-find13-timeouts.test.ts frontend/tests/validation-find6-compat.test.ts'

# Eventos perdidos (1 falha esperada: 273/400)
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeck-server --test validation_find13_events -- --nocapture'

# Shutdown (2 falhas esperadas: orçamento 20 s > 15 s; execução ~24,81 s)
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeckd --test validation_find13_shutdown -- --nocapture --test-threads=1'

# Dashboard PTY (1 passa, 1 falha esperada: 770,5 ms > 250 ms)
docker compose --profile dev run --rm --no-deps -T -e RUST_BACKTRACE=0 dev bash -c \
  'cargo test --locked -p zerodeck-updater --test validation_find14_dashboard -- --nocapture'
```

Nenhuma correção de produção foi feita; os testes acima permanecem vermelhos onde descrevem os defeitos, prontos para virar a regressão verde depois da correção.
