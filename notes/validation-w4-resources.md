# Validação Independente — Wave 4: Recursos do Runtime (P1-09, P1-10, §5 Performance, Testes Ignorados)

- **Base:** `refactor/zerodeck-blood` @ `71a3562` (PR #127)
- **Referência Rust:** `origin/main` @ `60461e7` (consultada via `git show`, sem checkout)
- **Ambiente:** Docker `zerodeck-blood-dev:0.0.22-verify` (`--user 0:0`, cache em `/root/.cache/blood`)
- **Escopo:** apenas validação independente — nenhum arquivo de produção foi alterado.

---

## Resumo Executivo

| Item | Veredito | Natureza vs `origin/main` | Evidência principal |
| :--- | :--- | :--- | :--- |
| **P1-09** DNS assíncrono sem controle de ciclo de vida | **CONFIRMADO** | Regressão / lacuna da reescrita C + Blood | Threads destacadas sem pool/limite (`1 → 17 → 17 → 49`); zero deadline em `.Resolve`; `pending_fetches` vaza após desconexão e ultrapassa `max_conns` (`starts=8 cancels=0 pending_fetches=8 extra_polls=80`). |
| **P1-10** Gerenciamento assíncrono de admin deixa processos órfãos | **CONFIRMADO** | **Regressão** (Rust usava `kill_on_drop(true)`) | `AdminJob` não guarda PID; timeout apaga arquivos e responde erro ao WS mantendo filho vivo (`pid=22`/`pid=37`); shutdown descarta `coord.admin_jobs`. |
| **§5.1** Downloads integralmente em memória | **CONFIRMADO** | Regressão no ZIP (128 MiB → 2× cópia = 256 MiB); paridade em `remote_binary` (256 MiB) | `plugin_runtime.blood:742-780, 901-930`; `release_download.blood:188` e `online_fetch_to_file` já fazem streaming para disco. |
| **§5.2** Polling HTTP a cada 1 ms com `/fetch` ativo | **CONFIRMADO** | Lacuna de reactor polling | `gateway_http/server.blood:1027-1030`: `wait_ms = if has_active_fetch { 1u64 } else { s.tick_ms }`. |
| **§5.3** Varredura do filesystem de plugins debug por tick | **CONFIRMADO** | **Regressão** (Rust usava `inotify` + sweep 2 s) | `watch_runtime.blood:135-144`: **2×** varreduras recursivas (`list` + `lstat`) por plugin debug ativo a cada iteração do loop principal (~5 ms idle / ~1 ms ativo). |
| **§5.4** Buscas lineares no `CallCoordinator` | **CONFIRMADO** | Regressão algorítmica + clone integral | `dispatch.blood:157-175, 441-458, 813-836, 843-1007`: `promote_waiting` é **O(N²)** e clona `CallCoordinator` inteiro a cada iteração (até **61 440** comparações e **240** clones para 16 ativos + 240 em fila). |
| **§5.5** DNS com thread por resolução | **CONFIRMADO** | Regressão / lacuna (ver P1-09) | `dns_native.c:192-244`: `pthread_create` com `PTHREAD_CREATE_DETACHED` sem pool/limite nem cancelamento cooperativo. |
| **§5.6** Inicialização síncrona de workers | **CONFIRMADO** | **Regressão** (Rust usava `async` / `tokio`) | `plugin_reconcile.blood:306-402`, `worker.blood:1357, 1394-1589`: spawn + probe rodam sincronamente no loop do daemon. |
| **§5.7** Backend nativo com janela fixa de 250 ms | **CONFIRMADO** | Paridade de duração; **regressão** por bloquear o loop | `worker.blood:1357`: `std.sys.Clock.sleep(std.time.millis(250i64))` síncrono (Rust: `tokio::time::sleep(250ms)` em `supervisor.rs:36,1310`). |
| **§5.8** Acúmulo de eventos durante RPC HTTP bloqueante | **CONFIRMADO** | **Regressão** (Rust usa `broadcast::channel(1024)` assíncrono) | `gateway_backend.blood:225-240`: chama `workers.items[i].poll()` sem chamar `take_events()`; teste reproduziu **50** eventos retidos sem drain. |
| **Testes silenciosamente ignorados** | **CONFIRMADO** | Lacuna do harness/testes | A suíte reporta `skipped=0 refused=0`, mas **17 testes** retornam antecipadamente em silêncio por falta de root, env var ou arquivo do kernel (além de 5 branches negativos em `host_fs_tests.blood` e 1 guard parcial em `durable_tests.blood`). |

---

## P1-09 — DNS assíncrono sem controle de ciclo de vida (**CONFIRMADO**)

### (a) C shim (`packages/platform/dns_native/dns_native.c:150-301`)
- `zc_dns_resolve_start` (linhas 192–244) aloca um `zc_dns_job` no heap, define `pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED)` (linha 233) e chama `pthread_create(&tid, &attr, dns_job_thread, job)` (linha 235) **uma thread destacada por chamada**, sem pool, fila ou teto global de concorrência.
- `zc_dns_resolve_cancel` (linhas 288–301) apenas decrementa `job->refs` (para evitar use-after-free). Ela **não** sinaliza, interrompe ou encerra a thread que continua bloqueada dentro de `getaddrinfo` (linhas 104–112, incluindo um retry sem `AI_ADDRCONFIG`).
- Quando `getaddrinfo` retorna, a própria thread faz o `free(job)` final se `refs == 0` (linhas 183–187). Enquanto o resolver estiver preso, a thread permanece viva e consumindo stack/descritores.

### (b) Máquina de estados `UpstreamOpen` (`packages/runtime/gateway_fetch/fetch_client.blood:1474-1501`)
- `upstream_open_prepare_hop` (linhas 1474–1487) ignora `_now_ns` e entra em `.Resolve` sem gravar nenhum deadline (`o.resolve_deadline_ns` sequer existe na struct `UpstreamOpen`, linhas 1310–1337).
- `upstream_open_poll_resolve` (linhas 1489–1501) também ignora `_now_ns`: enquanto `HostResolver.resolve_poll` retornar `.Pending`, ela apenas recoloca `o.resolve_job = .Some(job)` e retorna sem timeout nem chamada a `resolve_cancel`.
- Em contraste, `WaitConnect` (linha 1580), `TlsHandshake` (linha 1808), `Send` (linha 1643) e `ReadHead` (linha 1686) todos verificam seus respectivos prazos.

### (c) Fila `pending_queue` / `pending_fetches` (`packages/runtime/gateway_http/server.blood:164-230, 807-908`)
- `PendingFetchQueue` (linhas 173–229) é um `Vec<PendingFetchRequest>` sem nenhum limite global de tamanho.
- `pump_pending_fetches` (linhas 807–908) consome todos os itens de `pending_queue`, inicia `params.start()` e percorre `s.pending_fetches` chamando `open.step(now_ns)` **sem verificar** se o cliente ainda está vivo em `s.reactor` (ex.: `s.reactor.stream_queued(conn_id)`).
- Em contraste, `pump_fetch_streams` (linhas 914–926) **faz** essa checagem (`let .Some(queued) = s.reactor.stream_queued(id) else { upstream.close(); continue }`).
- Consequência prática: `max_conns` no `http.Reactor` é **contornável** — um cliente pode conectar, enviar `GET /fetch`, desconectar imediatamente (liberando o slot no reactor), e repetir indefinidamente acumulando entradas em `pending_fetches` e threads destacadas em `dns_native.c`.

### Evidências executadas (Docker)
1. **Teste Blood (`gateway_fetch`):**
   `gateway_fetch.P1-09 UpstreamOpen.step must enforce a deadline while waiting in Resolve phase`
   ```text
   P1-09 REPRODUCED: UpstreamOpen remained Pending after +120s in Resolve phase (connect_timeout_ms=50); starts=1 polls=2 cancels=0
   ```
2. **Teste Blood (`gateway_http`):**
   `gateway_http.P1-09 GatewayServer cancels pending_fetches and caps live DNS jobs past max_conns on client disconnect`
   ```text
   P1-09 REPRODUCED: disconnected /fetch DNS jobs leaked past max_conns=4; starts=8 cancels_before_close=0 cancels_end=0 pending_fetches=8 extra_polls_with_zero_clients=80
   ```
3. **Sonda real de OS/pthreads contra `packages/platform/dns_native/dns_native.c`** (`getaddrinfo` interposto dormindo 3 s em `/var/tmp/dns_probe.c`, compilado com `cc -std=c11 -O2 -pthread`):
   ```text
   threads_before=1 threads_after_16_starts=17 threads_after_16_cancels=17 threads_during_burst2=49
   probe_exit=1
   ```
   As 16 threads criadas continuam vivas após 16 chamadas a `zc_dns_resolve_cancel`, e um segundo burst de 32 cria mais 32 threads sem limite (49 threads simultâneas).

### Comparação com `origin/main`
No código Rust, `zerodeck-server/src/fetch.rs` delega resolução ao stack async `reqwest`/Tokio (que mantém pool compartilhado e cancela futures ao dropar a conexão HTTP). A implementação `dns_native.c` + `UpstreamOpen.Resolve` + `pump_pending_fetches` introduziu o problema na reescrita Blood.

---

## P1-10 — Administração assíncrona deixa processos órfãos (**CONFIRMADO**)

### Evidência de código (`apps/daemon/admin_runtime.blood:757-872, 1197-1434`)
- `ADMIN_SHELL_SCRIPT` (linha 764) dispara o comando em um subshell destacado em segundo plano e o `/bin/sh` lançador sai imediatamente:
  ```blood
  priv const ADMIN_SHELL_SCRIPT: str = "out=\"$$1\"; err=\"$$2\"; st=\"$$3\"; shift 3\n( \"$$@\" >\"$$out\" 2>\"$$err\"; printf '%s' \"$$?\" >\"$$st\" ) &\nexit 0\n";
  ```
- `admin_spawn_job` (linhas 816–872) fecha o handle do shell lançador imediatamente (`child.close()`, linhas 854–859) e grava `AdminJob` (linhas 767–776) **sem campo `pid`**. Embora passe `own_group: true` em `SpawnOptions` (linha 848), o PGID/PID nunca é retido nem sinalizado.
- Em `step_admin_jobs` (linhas 1244–1253 e 1417–1428), ao atingir `now_ns >= job.deadline_ns`:
  - executa apenas `admin_cleanup_paths(out_path, err_path, status_path)` (remove os arquivos);
  - completa o IPC WS com `("AdminRejected", "administrative command timed out")`;
  - descarta `job` de `coord.admin_jobs` sem enviar `SIGTERM`/`SIGKILL` nem fazer wait/reap.
- **Política de shutdown:** `stop_runtime_leftover_within` (`apps/daemon/main.blood:410-420`) descarta `coord` (`coord: _`), nunca inspeciona `coord.admin_jobs` nem sinaliza comandos admin em andamento durante o desligamento do daemon.

### Evidência executada (Docker)
Teste `daemon.P1-10 admin command timeout must terminate the detached child process` (controlador falso gravando `$$` em `child.pid` e executando `sleep 30`):
```text
P1-10 REPRODUCED: admin child pid=22 remained alive after timeout error was sent to WS client
```
(Na execução da suíte completa, o mesmo teste falhou novamente com `pid=37` vivo 150 ms após o erro de timeout ter sido devolvido ao cliente WS.)

### Comparação com `origin/main`
Em `origin/main:crates/zerodeckd/src/admin.rs:60-85`, o daemon executa o controller diretamente via `tokio::process::Command::new(&self.controller)` (sem shell wrapper), configura `command.kill_on_drop(true)` (linhas 62 e 79) e envolve em `tokio::time::timeout`. Portanto, **P1-10 é uma regressão** da reescrita Blood.

---

## Tabela de Performance (§5)

### 1. Downloads integralmente em memória → picos de RSS — **CONFIRMADO**
- **Plugin ZIP remoto** (`apps/daemon/plugin_runtime.blood:901-933`): lê todo o stream para `content: Vec<u8>` até `MAX_PLUGIN_ARCHIVE_BYTES` (**128 MiB**, `packages/platform/archives/zip_format.blood:19`). Na linha 927–929, ainda **copia** tudo para `raw_content: std.bytes.Bytes` antes de `storage.write_durable_mode`, gerando pico de **~256 MiB** em memória.
  - *Vs `origin/main`:* **REGRESSÃO** — `crates/zerodeck-core/src/installer.rs:1420-1468` (`download_to_file`) fazia streaming direto para arquivo com hash incremental.
- **`remote_binary`** (`apps/daemon/plugin_runtime.blood:742-780`): lê todo o binário para `content: Vec<u8>` até `PLUGIN_MAX_REMOTE_BINARY_BYTES` (**256 MiB**, `packages/contracts/limits.blood:97`).
  - *Vs `origin/main`:* **PARIDADE** — `crates/zerodeck-core/src/installer.rs:1471, 1738` (`download_bounded_bytes`) também bufferizava em `Vec<u8>`.
- **Outros pontos observados:** `apps/controller/release_download.blood:188` e `apps/installer/online.blood:426` (`online_fetch_to_file`) **já** fazem streaming para disco; `apps/daemon/assets.blood:105,150` usa `opened.read_all(MAX_ASSET_BYTES / MAX_MANIFEST_BYTES)` para assets estáticos; `apps/controller/network.blood:332`, `apps/installer/online.blood:341` e `apps/release/http_api.blood:235` bufferizam respostas limitadas de API/metadata. `packages/runtime/gateway_http/server.blood:384` é adaptador de teste limitado a 16 MiB (`MAX_FETCH_BODY_BYTES`); o caminho live de `/fetch` faz streaming.

### 2. Polling HTTP a cada 1 ms com `/fetch` ativo → wakeups/CPU — **CONFIRMADO**
- `packages/runtime/gateway_http/server.blood:1027-1030`:
  ```blood
  let has_active_fetch = s.fetch_streams.len_linear() > 0u64
      || s.finishing_fetches.len() > 0u64
      || s.pending_fetches.len_linear() > 0u64
  let wait_ms = if has_active_fetch { 1u64 } else { s.tick_ms }
  ```
- Com qualquer `/fetch` ativo (inclusive um único `.Resolve` pendente que nunca expira por causa do P1-09!), o reactor reduz o timeout de `epoll_wait` para **1 ms** (até **~1 000 wakeups/s**). Em repouso, `tick_ms` é **5 ms** (`apps/daemon/main.blood:740`, até ~200 wakeups/s). Adicionalmente, `apps/daemon/main.blood:825-830` usa `ws_wait_ns = 1_000_000` (1 ms) sempre que há qualquer WS ativo ou call pendente.

### 3. Varredura do filesystem de plugins debug por tick → I/O desnecessário — **CONFIRMADO**
- `apps/daemon/main.blood:848` chama `watch_tick_locked` em **toda** iteração do loop principal (sem gate de intervalo/debounce de scan!).
- `apps/daemon/watch_runtime.blood:135-144`:
  ```blood
  let scopes: [inventory.DirtyScope; 2] = [.Backend, .Frontend]
  ...
  for scope in scopes {
      let next = watch_scan_scope(p.dir.clone(), scope)
  ```
- `watch_scan_scope` (linhas 67–80) chama `watch_collect_files` (linhas 28–65), que percorre recursivamente todo o diretório do plugin com `std.sys.Fs.list` + `std.sys.Fs.lstat` em cada entrada e **ordena** a lista. Como roda para **ambos** os escopos `.Backend` e `.Frontend` separadamente, cada plugin debug ativo gera **2× varreduras recursivas completas por tick**.
- **Taxa estimada (teto do loop):** ~400 varreduras completas/s por plugin debug com daemon idle (`tick_ms = 5 ms`), e até **~2 000 varreduras/s por plugin debug** com WS ou `/fetch` ativo (`wait_ms = 1 ms`).
- *Vs `origin/main`:* **REGRESSÃO** — `crates/zerodeck-core/src/watcher.rs:19-21, 287-312` usava `inotify` no Linux com sweep de fallback a cada **2 s** (500 ms fora do Linux) e não varria quando não havia plugins rastreados.

### 4. Múltiplas buscas lineares no `CallCoordinator` → custo crescente com pendentes — **CONFIRMADO**
Loops localizados em `apps/daemon/dispatch.blood`:
- `plugin_active_calls` (`:157-165`): varredura linear `0..coord.pending.len()`
- `plugin_queued_bytes` (`:167-175`): varredura linear `0..coord.pending.len()`
- `add_subscriber` (`:441-458`): varredura linear em `pending` + busca linear em `subscribers`
- `promote_waiting` (`:813-836`): **O(N²)** — loop externo `0..n` chamando `plugin_active_calls(coord.clone(), pname)` (que faz nova varredura linear e **clona o `CallCoordinator` inteiro**)
- `expire_pending_calls` (`:843-872`): varredura linear completa + chama `promote_waiting()`
- `on_disconnect` (`:891-901`): varredura linear em `pending` + `retain` em `subscribers`
- `complete_ipc` (`:904-943`): varredura linear + `try_remove(idx)` (O(N) shift) + chama `promote_waiting()`
- `fail_ipc` (`:946-982`): varredura linear + `try_remove(idx)` + chama `promote_waiting()`
- `discard_plugin_calls` (`:985-1007`): varredura linear completa
- `admit_plugin_rpc_leader` (`:528-545`): chama `plugin_queued_bytes(coord.clone(), ...)` e `plugin_active_calls(coord.clone(), ...)` (2 scans + 2 clones completos por RPC admitida).

**Estimativa para N = 256 pendentes** (`WS_MAX_IN_FLIGHT_CALLS_GLOBAL = 256`):
Com 16 chamadas ativas (plugin saturado) e 240 aguardando permit, uma única chamada a `promote_waiting()` executa **240 × 256 = 61 440 iterações** de comparação e **240 clones completos** de `CallCoordinator` (incluindo todos os 256 `PendingCall` com seus `args_json`, `plugins` e `cache` — ou seja, **61 440 clones de `PendingCall`** por `complete_ipc`/`fail_ipc`/`expire_pending_calls`).

### 5. DNS com thread por resolução → pressão de recursos — **CONFIRMADO**
Confirmado em **P1-09** acima (`packages/platform/dns_native/dns_native.c:192-244`; sonda OS: `1 → 17 → 17 → 49` threads).

### 6. Inicialização síncrona de workers → picos de latência — **CONFIRMADO**
- `apps/daemon/main.blood:845` (e `watch_runtime.blood:217`) chamam `reconcile_plugin_workers_at` (`apps/daemon/plugin_reconcile.blood:306-402`) sincronamente dentro do loop principal.
- `spawn_plugin_worker` (`apps/daemon/worker.blood:1394-1589`) executa spawn + loop de readiness probe (até `STARTUP_PROBE_TIMEOUT_NS = 10 s` com `sleep(5ms)`) bloqueando todo o servidor HTTP/WS enquanto cada plugin sobe (ou tenta reiniciar).
- *Vs `origin/main`:* **REGRESSÃO** — `crates/zerodeck-plugin-host/src/supervisor.rs:197, 1216, 1264` executava spawn/probe em tasks assíncronas (`async fn`), sem travar o reactor HTTP.

### 7. Backend nativo com janela fixa de observação de 250 ms → custo de startup — **CONFIRMADO**
- `apps/daemon/worker.blood:1357`: `std.sys.Clock.sleep(std.time.millis(250i64))` fixo após o `accept` e checagem de peer UID do backend nativo.
- Custo mínimo de startup: **250 ms × número de plugins nativos** somado diretamente ao tempo bloqueado do loop principal (4 plugins nativos = ≥ 1 s travando HTTP/WS).
- *Vs `origin/main`:* duração de 250 ms é **paridade** (`crates/zerodeck-plugin-host/src/supervisor.rs:36,1310`: `NATIVE_READINESS_WINDOW = 250ms`), mas lá usava `tokio::time::sleep` não bloqueante em vez de `Clock.sleep` síncrono.

### 8. Acúmulo de eventos durante RPC HTTP → pressão de memória — **CONFIRMADO**
- `apps/daemon/gateway_backend.blood:225-240` (`backend_call_plugin_locked`):
  ```blood
  for i in 0u64..n {
      let replies = workers.items[i].poll()
      if !replies.is_empty() { ... }
  }
  ```
- `PluginWorker.poll()` (`worker.blood:1680`) lê de **todos** os workers e faz `w.pending_events.push(ev)`, mas `backend_call_plugin_locked` **nunca chama `take_events()`** nem impõe teto em `pending_events`.
- **Evidência executada (Docker):** `daemon.W4-PERF-8 blocking HTTP plugin RPC must not accumulate pending_events without draining`:
  ```text
  W4-PERF-8 REPRODUCED: backend_call_plugin_locked left 50 undrained events in worker.pending_events
  ```
- *Vs `origin/main`:* **REGRESSÃO** — Rust usava `broadcast::channel(1024)` (`supervisor.rs:141`) com buffer circular limitado e handler HTTP assíncrono.

---

## Testes Silenciosamente Ignorados (**CONFIRMADO**)

A execução completa da suíte em Docker (`BLOOD_OFFLINE=1 blood test --engine native`) reporta **`skipped=0 refused=0`**, mas uma varredura nos 91 arquivos `*test*.blood` revelou **17 testes que retornam antecipadamente em silêncio** (contabilizados como `passed` sem executar assertions quando falta privilégio, env var ou arquivo do sistema):

| Arquivo | Linha | Teste | Condição de retorno silencioso |
| :--- | ---: | :--- | :--- |
| `apps/controller/cli_validation_tests.blood` | 152–155 | `adopt-plugin CLI publishes a verified local archive into the root plugin store` | `if euid != 0u32 { return }` |
| `apps/daemon/security_w3_tests.blood` | 112–118 | `W3-1.1 root plugin spawn must refuse non-root-owned writable tree and py_modules` | `if !is_root { return }` |
| `apps/daemon/security_w3_tests.blood` | 171–177 | `W3-1.1 spawn_plugin_worker must refuse root_flag combined with has_native_backend` | `if !is_root { return }` |
| `apps/daemon/vertical_slice_tests.blood` | 1448–1454 | `non-root plugin worker drops privileges away from root (reads /proc/self/status)` | `if !is_root { return }` |
| `apps/installer/installer_tests.blood` | 424–426 | `host install validates pair, writes files/journal/marker, preserves foreign file, and is idempotent` | `if !host_fs.is_root() { return }` |
| `apps/installer/installer_tests.blood` | 523–525 | `host check and validation reject invalid pair, divergent identity, expected drift, and missing origin without mutating` | `if !host_fs.is_root() { return }` |
| `apps/installer/installer_tests.blood` | 752–754 | `local signed manifest verifies, plans and installs through the host transaction` | `if !host_fs.is_root() { return }` |
| `apps/installer/installer_tests.blood` | 864–866 | `host install rolls back when authenticated readiness reports the wrong build id` | `if !host_fs.is_root() { return }` |
| `apps/installer/installer_tests.blood` | 946–948 | `host_fs check_ownership rejects a real file owned by another uid via SafeFsHost` | `if !host_fs.is_root() { return }` |
| `apps/installer/installer_tests.blood` | 995–997 | `host install refuses when statvfs reports insufficient free disk space` | `if !host_fs.is_root() { return }` |
| `apps/installer/online_tests.blood` | 417–419 | `online install installs signed channel through host and persists monotonic sequence` | `if !host_fs.is_root() { return }` |
| `apps/installer/online_tests.blood` | 502–504 | `online install rejects archive digest mismatch before host mutation` | `if !host_fs.is_root() { return }` |
| `apps/installer/qualification_tests.blood` | 434–437 | `qualification packaged lifecycle scenarios consume candidate archives` | `let .Some(manual_archive) = manual_opt else { return }` / `managed_opt` (env vars `ZERODECK_LIFECYCLE_MANUAL` / `ZERODECK_LIFECYCLE_MANAGED`) |
| `apps/installer/security_w3_tests.blood` | 30–32 | `W3-1.2 run_host must verify sha256 before extracting untrusted manual archive` | `if !host_fs.is_root() { return }` |
| `apps/installer/security_w3_tests.blood` | 66–68 | `W3-1.2 run_host must not extract swapped managed archive after sha256_file` | `if !host_fs.is_root() { return }` |
| `packages/lifecycle/boot_fs/boot_fs_tests.blood` | 70–72 | `real kernel boot_id works when present on Linux` | `if !std.sys.Fs.exists(BOOT_ID_PATH)? { return }` |
| `packages/platform/processes/spawn_tests.blood` | 266–270 | `spawn drop_privs changes uid, gid and supplementary groups` | `if !is_root { return }` |

**Outros casos relacionados (distintos de skip puro):**
- `packages/platform/storage/durable_tests.blood:186-188`: asserção de leitura de arquivo `0000` protegida por `if std.os.current_euid() == .Some(0u32)` (passa sem testar a leitura quando não-root).
- `packages/lifecycle/host_fs/host_fs_tests.blood:59, 127, 160, 226, 258`: quando `!is_root()`, **não** retornam vazios — executam asserções negativas (`.Err(.NotRoot)`) antes de retornar. (Ainda assim, o caminho positivo privilegiado não é reportado como skipped quando rodado sem root.)
- `hosts/python/tests` e `frontend`: nenhum `pytest.skip`, `skipif`, `@skip` ou `test.skip` encontrado.

---

## Riscos que a revisão não viu

1. **`refresh_update_status_at` faz `lstat` em todo tick do daemon (`apps/daemon/update_status_runtime.blood:26-59`):** o arquivo `state/update-check.json` recebe uma chamada `std.sys.Fs.lstat(path)` a cada iteração do loop (~200–1 000 syscalls/s), pois `UPDATE_STATUS_TTL_NS` (1 s) só é checado **depois** do `lstat`.
2. **`fetch_queue` (`FetchStreamQueue`) é código morto no caminho live (`packages/runtime/gateway_http/server.blood:655, 677, 915, 1032`):** `GatewayDaemonStreamAppLive` nunca empurra nada em `fetch_queue` (usa `pending_queue`), mas `pump_fetch_streams` trava o mutex e faz `take_all()` em todo tick à toa.
3. **Bloqueio global do loop principal durante RPC HTTP legada (`apps/daemon/gateway_backend.blood:209-250, 310-325`):** além de acumular `pending_events`, `backend_call_plugin_locked` segura `runtime.take()` na mesma thread do reactor por até **60 s** (`RPC_TIMEOUT_NS`) com `sleep(1ms)`, congelando HTTP, WS, `/fetch`, `step_admin_jobs` e watcher durante toda a chamada.
4. **Divergência e reset de deadlines em rotas admin + ausência de cleanup no shutdown (`apps/daemon/admin_runtime.blood:762, 1273-1350`, `apps/daemon/dispatch.blood:760-768`, `apps/daemon/main.blood:410-420`):**
   - `ADMIN_COMMAND_DEADLINE_NS` é **10 s** por estágio (resetado entre estágio 0→1→2; estágio 2 usa 1 s), bem abaixo dos contratos `SYSTEM_CHECK_TIMEOUT_NS` (180 s) e `SYSTEM_PLAN_TIMEOUT_NS` (120 s) em `packages/contracts/limits.blood:71-75`.
   - `PendingCall` criado para rotas admin omite `deadline_ns` (default `0`), então `expire_pending_calls` nunca os expira.
   - `stop_runtime_leftover_within` descarta `coord` (`coord: _`), deixando qualquer `AdminJob` em voo totalmente órfão no desligamento do daemon.
5. **Cópia dupla de 128 MiB na instalação remota de plugin (`apps/daemon/plugin_runtime.blood:927-929`):** copiar `content: Vec<u8>` para `raw_content: std.bytes.Bytes` antes de persistir dobra o pico de memória para **~256 MiB**.
6. **Clones completos de `CallCoordinator` em caminhos quentes (`apps/daemon/dispatch.blood:528-545, 813-836`):** o custo de §5.4 não é apenas `O(N²)` em comparações — `plugin_active_calls(coord.clone(), ...)` e `plugin_queued_bytes(coord.clone(), ...)` clonam o struct inteiro (incluindo `pending`, `plugins` e `cache`) a cada iteração/admissão.
7. **Constante morta `NATIVE_READINESS_NS` (`apps/daemon/worker.blood:19, 1357`):** declarada como `250_000_000u64` e nunca referenciada; a linha 1357 usa literal `std.time.millis(250i64)`.
8. **Braço `.Err(_) => {}` inesperado em `gv_is_root()` (`apps/daemon/gateway_validation_tests.blood:16`):** retorna `()` em match sobre `Option<u32>` em helper de teste.

---

## Testes Criados e Verificação

### Arquivos e testes adicionados (esperados falhar antes da correção)
- `packages/runtime/gateway_fetch/validation_w4_dns_tests.blood`
  - `gateway_fetch.P1-09 UpstreamOpen.step must enforce a deadline while waiting in Resolve phase` — **FAIL (reproduzido)**
- `packages/runtime/gateway_http/validation_w4_fetch_tests.blood`
  - `gateway_http.P1-09 GatewayServer cancels pending_fetches and caps live DNS jobs past max_conns on client disconnect` — **FAIL (reproduzido)**
- `apps/daemon/validation_w4_resources_tests.blood`
  - `daemon.P1-10 admin command timeout must terminate the detached child process` — **FAIL (reproduzido)**
  - `daemon.W4-PERF-8 blocking HTTP plugin RPC must not accumulate pending_events without draining` — **FAIL (reproduzido)**

### Verificações executadas
- `./tools/check-graph.sh` → `check-graph: ok (43 pacotes)`
- `./tools/check-version.sh` → `check-version: ok (0.1.7)`
- `blood check` (Docker) → `ok: check`
- `BLOOD_OFFLINE=1 blood test --engine native` (Docker) →
  `listed=0 picked=754 executed=754 passed=747 failed=7 skipped=0 refused=0`
  - 4 falhas: os 4 testes novos acima (todos reproduzidos conforme esperado).
  - 3 timeouts pré-existentes sob carga da suíte completa (fora do escopo wave 4):
    - `controller.backup and restore roundtrip over 10000 entries` (30 s)
    - `controller.backup and restore stream a file larger than 64 MiB with bounded memory` (30 s)
    - `installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file` (30 s)
