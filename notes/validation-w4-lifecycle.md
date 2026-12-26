# Validação independente — wave 4, ciclo de vida assíncrono de plugins (P1-04, P1-05, P1-06, P1-07)

## Escopo e método

- Base validada: branch `refactor/zerodeck-blood`, head `71a3562` (PR #127). Referência Rust:
  `origin/main` (`60461e7a15523d70899c13206f2763059597f260`), consultada com `git show`, sem
  checkout.
- Nenhum código de produção foi alterado. Foram adicionados apenas o arquivo de testes
  `apps/daemon/plugin_lifecycle_w4_tests.blood` e este relatório.
- Execução exclusivamente em Docker com a imagem `zerodeck-blood-dev:0.0.22-verify`, cache em
  `/root/.cache/blood` e temporários em `/var/tmp`.
- Comando base obrigatório executado:

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify \
  sh -lc 'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1;
  blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -5'
```

- `blood check` terminou em `ok: check`. O resumo do `blood test --engine native` na suíte
  completa (timeout padrão de 30 s) foi:

```text
listed=0 picked=755 executed=755 passed=747 failed=8 skipped=0 refused=0
```

  Desses 8, 5 são os testes novos abaixo (falham de propósito no estado atual). Os outros 3 são
  timeouts de 30 s em testes pré-existentes (`controller.backup and restore` dois casos e
  `installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file`), que
  passam com `--timeout 60`; reexecutando só os falhos com `--timeout 60 --failed`:
  `listed=0 picked=8 executed=8 passed=3 failed=5 skipped=0 refused=0`.

- Os cinco testes novos, executados isoladamente com `--timeout 90 --show-output`, falham todos:

```text
listed=0 picked=5 executed=5 passed=0 failed=5 skipped=0 refused=0
```

### Testes criados

Todos em `apps/daemon/plugin_lifecycle_w4_tests.blood` (arquivo novo, descoberto
automaticamente pelo `blood test`):

1. `P1-04 slow remote plugin install blocks real daemon /healthz and websocket`
2. `P1-05 slow worker startup blocks reconciliation of healthy worker and /healthz`
3. `P1-06 writable archive mutated between hash and extraction swaps extracted plugin payload`
4. `P1-07 startup reconciliation recovers a restored tree beside a stale published journal`
5. `P1-07 parked previous tree without journal is not orphaned at startup`

### Resumo dos vereditos

| Achado | Veredito | Regressão vs `origin/main`? |
|---|---|---|
| P1-04 — instalação/atualização bloqueia o daemon e baixa para memória | **CONFIRMADO** | Lacuna de porte: Rust usa download assíncrono em streaming para arquivo; Blood executa síncrono no reactor e bufferiza o archive |
| P1-05 — recuperação automática de workers bloqueante | **CONFIRMADO** | Lacuna de porte: Rust aguarda readiness de forma assíncrona (`tokio::time::timeout`/`sleep`); Blood espera sincronamente no reactor |
| P1-06 — TOCTOU do arquivo de plugin | **CONFIRMADO** | Lacuna de porte/endurecimento: Rust de plugin também usa o mesmo fd, mas o updater Rust e o instalador de host Blood já usam cópia privada 0600; o manager de plugins Blood não |
| P1-07 — janelas de perda/ambiguidade transacional | **CONFIRMADO** | (a) e (b) herdados do desenho Rust (que tem o mesmo padrão); (c) lacuna de porte: reconciliador Blood não restaura backups órfãos sem journal como o Rust faz |

---

## P1-04 — instalação e atualização de plugins ainda congelam o daemon

### Localização e comportamento atual

- `apps/daemon/main.blood:174-180` (e o caminho `FullSync` em `main.blood:209-216`) chama
  `install_plugin_managed_with_workers` diretamente dentro de `process_ws_message`. A chamada
  ocorre no mesmo fluxo do reactor HTTP/WS; o timeout de rota de 30 min não torna a operação
  assíncrona.
- `apps/daemon/plugin_runtime.blood:864-934`: o download remoto chama
  `gateway_fetch.open_upstream_pinned` (`874-881`) e consume o corpo em laço síncrono com
  `upstream.read_chunk()` (`903-922`), acumulando tudo em `content = Vec.new<u8>()` (`901-923`).
  Somente após o EOF cria `raw_content` (`927-928`, segunda cópia do buffer) e grava o arquivo
  temporário `0o600` (`929`). `UpstreamStream.read_chunk` é bloqueante
  (`packages/runtime/gateway_fetch/fetch_client.blood:760-853`, usando `read_stream_some` com
  deadline de `idle_timeout_ms`), embora exista a variante `try_read_chunk` para reactor.
- `apps/daemon/plugin_runtime.blood:714-763`: `remote_binary` repete o padrão síncrono
  `upstream.read_chunk()` + `content.push_bytes(...)` (`741-756`), depois hash em memória
  (`765`) e escrita (`783`).
- Limites conferidos: `MAX_PLUGIN_ARCHIVE_BYTES` = `archives.DEFAULT_MAX_ARCHIVE_BYTES` =
  128 MiB (`plugin_runtime.blood:6`, `packages/platform/archives/zip_format.blood:20`) coincide
  com `contracts.limits.PLUGIN_MAX_ZIP_BYTES = 134217728`
  (`packages/contracts/limits.blood:93`). `remote_binary` usa
  `contracts.limits.PLUGIN_MAX_REMOTE_BINARY_BYTES = 268435456` (256 MiB,
  `limits.blood:97`, `plugin_runtime.blood:698`). Extração total limitada a 512 MiB
  (`plugin_runtime.blood:7`), mas cada entrada é acumulada em `Vec<u8>` antes da escrita
  (`436-454` ZIP e `508-524` TAR), com entrada individual de até 64 MiB
  (`zip_format.blood:DEFAULT_MAX_ENTRY_BYTES`).
- Comparação com `origin/main` (Rust):
  - `crates/zerodeck-core/src/installer.rs:1419-1465` (`download_to_file`) grava o archive em
    arquivo temporário `.download-<uuid>.zip` em streaming, atualizando o SHA-256 a cada chunk;
    não há `Vec` do archive completo. O caminho é `async` com `tokio` (`next_chunk_with_timeout`).
  - `crates/zerodeck-core/src/manager.rs:560-690` chama `prepare_staged_plugin` antes do lock do
    ciclo de vida; o download/extrato ocorre em `await`/`run_blocking`, não no reactor.
  - `remote_binary` no Rust (`installer.rs:1471-1535`, `1738-1755`) também bufferiza em memória
    via `download_bounded_bytes` (até 256 MiB): esse subponto é paridade com o Rust, mas o
    archive ZIP não é.

### Prova com daemon real

O teste `P1-04...` inicia o `run_daemon_with_ready` real, com um servidor HTTP lento em
`172.17.0.x` que envia o `fixture-plugin.zip` em blocos de 128 bytes com `0.45 s` de pausa
(~2 s de download). O helper Python espera o `READY` do daemon, obtém token, abre duas conexões
WS, dispara `loader/install_plugin` (`[url, "FixturePlug", "1.0.0", sha, null, false]`) e, 300 ms
após o primeiro bloco do servidor, mede em paralelo `GET /healthz` e `UTILITIES/ping` por WS.

Saída real (trecho relevante):

```text
P1-04 daemon_exit=0 result={"url": "http://172.17.0.3:44957/plugin.zip", "server_ip": "172.17.0.3", "install_ms": 2146, "install_reply": "{\"type\":1,\"id\":10,\"result\":{\"name\":\"FixturePlug\",\"directory\":\"FixturePlug\",\"version\":\"1.0.0\",\"sha256\":\"9373cbe8465d254915a3e0f4b02b4b74d3111edb54d76020fe73174d307f6da2\",\"replaced_existing\":false}}", "install_ok": true, "ws_ms": 1835, "ws_reply": "{\"type\":1,\"id\":99,\"result\":\"pong\"}", "health_ms": 1837, "health_status": 200, "streaming_temp_seen": false}
P1-04 REPRODUCED: synchronous remote download blocked the reactor (install_ms=2146, /healthz=1837ms, WS ping=1835ms)
```

- A instalação levou 2146 ms; `/healthz` levou **1837 ms** e o ping WS **1835 ms** (o limite
  esperado no teste é < 250 ms).
- `streaming_temp_seen=false`: durante o streaming do servidor não existia nenhum
  `.download-*.zip` no `plugins_dir`, confirmando que o corpo inteiro foi bufferizado antes de
  qualquer escrita em disco. O teste também falha explicitamente por isso se a latência passar.

**Veredito: CONFIRMADO.** O bloqueio é real no daemon real; o archive é acumulado em memória
(`content` + cópia em `raw_content`) e só depois gravado. O download em streaming do Rust é
regressão/lacuna de porte.

---

## P1-05 — recuperação automática de workers continua bloqueante

### Localização e comportamento atual

- `apps/daemon/plugin_reconcile.blood:306-401`: `reconcile_plugin_workers_at` percorre o catálogo
  em um único laço (`375-399`) e chama `spawn_plugin_worker(cfg, p, gen)` (`389`) de forma
  síncrona. Não há estado de spawn pendente nem retomada: só depois que o worker devolve READY
  o laço avança para o próximo plugin.
- `apps/daemon/worker.blood:1394-1592` (`spawn_plugin_worker`) envia o probe `type:3`
  (`1529-1537`) e entra em `loop` com `std.sys.Net.recv_upto` + `std.sys.Clock.sleep(5ms)`
  (`1538-1591`) até `is_startup_ready` ou `STARTUP_PROBE_TIMEOUT_NS = 10 s`
  (`worker.blood:10,1533-1536,1586-1588`). O `main.blood:844-845` chama
  `poll_workers` e `reconcile_plugin_workers_at` no mesmo laço que atende HTTP/WS/healthz.
- Backend nativo: `apps/daemon/worker.blood:1180-1389` (`spawn_native_worker`) faz
  `accept` síncrono com deadline de `STARTUP_PROBE_TIMEOUT_NS` (`1321-1338`) e depois
  `std.sys.Clock.sleep(std.time.millis(250i64))` fixo (`1357`) para a janela de observação —
  o valor coincide com `NATIVE_READINESS_NS = 250_000_000` (`worker.blood:19`), mas a constante
  não é usada no código, o sleep é literal.
- O mesmo bloqueio também existe no startup do daemon: `main.blood:680-708` chama
  `spawn_plugin_worker` sequencialmente para todos os plugins antes de abrir o listener/READY.

### Prova com daemon real

O teste `P1-05...` cria dois plugins: `01-slow`/`SlowP05` (na primeira subida rápido; ao
reimportar, grava `data/slow-importing` e dorme 2,5 s antes de definir `Plugin`) e
`02-healthy`/`HealthyP05` (rápido). Depois do READY, o helper identifica os dois processos
workers em `/proc`, envia `SIGKILL` aos dois, espera o marcador `slow-importing` (o worker lento
já está no `spawn_plugin_worker`), mede `GET /healthz` e o tempo até o worker saudável renascer.

Saída real:

```text
P1-05 daemon_exit=0 result={"initial_slow_pids": [31], "initial_healthy_pids": [32], "importing_seen": true, "health_ms": 2888, "health_status": 200, "healthy_restart_ms": 4560, "healthy_restarted": true, "new_healthy_pids": [49], "slow_restart_ms": 4560}
P1-05 REPRODUCED: slow worker startup blocked reconciliation (healthy_restart_ms=4560, healthy_restarted=true, /healthz=2888ms)
```

- `/healthz` ficou **2888 ms** bloqueado (esperado < 300 ms).
- O worker saudável só renasceu após **4560 ms** (esperado < 1000 ms), apesar de seu código não
  ter nenhuma espera; ficou atrás do `spawn_plugin_worker` lento na mesma chamada de
  reconciliação. O valor inclui a parada/reap do worker morto e o sleep de 2,5 s.
- `importing_seen=true` confirma que a medição ocorreu com o worker lento no probe de READY.

**Veredito: CONFIRMADO.** `spawn_plugin_worker` espera READY de forma síncrona (até 10 s) no
laço do reactor; backend nativo também bloqueia no `accept` e no sleep fixo de 250 ms. Em Rust
(`crates/zerodeck-plugin-host/src/supervisor.rs:513-555,1300-1325,1347`) a espera usa
`tokio::time::timeout`/`sleep` assíncronos, sem travar o reactor.

---

## P1-06 — TOCTOU dos arquivos de plugins não foi completamente eliminado

### Localização e comportamento atual

- `apps/daemon/plugin_runtime.blood:354-389` (`open_verified_archive`) abre o caminho com
  `ReadNonBlockNoFollow` (`355`), valida `fstat` (`364-382`) e calcula SHA-256 com `hash_fd`
  sobre o mesmo fd (`383-384`). `hash_fd` (`310-338`) lê por `read_at` e só verifica se o
  arquivo cresceu além de `size` (`331-336`).
- `extract_verified_archive` (`535-545`) e `extract_zip_archive` (`407-466`) reutilizam o
  mesmo fd, mas `ZipReader.from_fd` e `open_entry` leem o conteúdo por `read_at` no momento da
  extração (`packages/platform/archives/zip_reader.blood:152-175,179-203,253-267`). O fd
  impede troca de caminho/symlink, porém não impede que outro processo com escrita no mesmo
  inode altere os bytes entre o hash e a extração (ou mesmo durante a extração).
- `open_verified_archive` só retorna `VerifiedArchive`; não cria cópia privada `0600` do
  conteúdo. `sha256_file_hex` (`392-400`) é outro caminho que também confia no mesmo fd.
- Comparação com `origin/main`:
  - No Rust do plugin (`crates/zerodeck-core/src/installer.rs:1372-1414`,
    `open_and_hash_local_file`), o instalador também mantém o mesmo `File`, faz `read` até EOF
    e `seek(0)` — também não usa cópia privada `0600`; logo o TOCTOU de mutação in-place do
    mesmo inode é uma lacuna herdada, não uma regressão exclusiva do porte.
  - O precedente de cópia privada existe no updater Rust:
    `crates/zerodeck-updater/src/host.rs:1176-1205` (`copy_verified`, destino
    `create_new` + modo `0o600`, hasheia enquanto copia) e no instalador de host Blood:
    `apps/installer/host_archive.blood:239-290` (`copy_verified`, `CreateNew`, `0o600`, copia
    em streaming). O manager de plugins Blood não aplica esse endurecimento.
- A alegação de que o Rust/instalador usa `copy_verified` é verdadeira para o updater/host
  installer, mas **não** para o `installer.rs` de plugins; ainda assim a falha Blood é real e o
  teste abaixo a demonstra.

### Prova

O teste `P1-06...` constrói dois ZIPs com o mesmo tamanho e a mesma estrutura, mudando somente o
payload de `dist/index.js` por outro de mesmo tamanho e **mesmo CRC32** (sufixo de 4 bytes
calculado por inversão linear do CRC32), com uma entrada `padding.bin` de 4 MiB e 40 arquivos
dummy antes de `dist/index.js` para dar janela determinística. O ZIP antigo fica `0666` em
diretório `0755` do root, e um watcher Python roda com `drop_privs(65534, 65534, [])` (outro
usuário). Assim que o watcher observa a criação de `.zerodeck-install-*.extract-staging` (depois
do hash e antes da extração), ele faz `pwrite` no mesmo inode no offset do payload, grava
witness com `uid=65534` e sai. A instalação é chamada com o SHA-256 do ZIP antigo.

Saída real:

```text
P1-06 install_ok=true witness=uid=65534 status=patched installed_exists=true swapped=true
P1-06 REPRODUCED: installation verified one archive hash then extracted swapped bytes from the same writable inode (witness=uid=65534 status=patched)
```

- O ZIP original foi aceito pelo hash; o arquivo foi mutado por **uid 65534** (outro usuário)
  no mesmo inode; a instalação retornou sucesso e extraiu `ATTACKER_SWAPPED_PAYLOAD` em
  `plugins/SwapPlug/dist/index.js`, com CRC válido para o cabeçalho antigo (o CRC foi mantido).

**Veredito: CONFIRMADO.** O mesmo fd elimina troca de caminho, mas não mutação in-place do
inode gravável. O teste reproduz o payload trocado em contexto de outro uid. O precedente
`copy_verified` 0600 existe no host installer/updater (Rust e Blood), mas falta no manager de
plugins Blood (e no Rust de plugins).

---

## P1-07 — recuperação transacional ainda tem janelas de perda de estado

### Localização e comportamento atual

1. **Falha do move do candidato ignora resultado da restauração e remove o journal**
   (`apps/daemon/plugin_runtime.blood:1142-1161`). Após parquear o alvo existente em
   `backup_path` (`1144-1150`), o `rename_os(staged_dir, target_path)` é testado (`1152`); no
   ramo de erro:
   - `1156`: `let _ = try std.sys.Fs.rename_os(backup_path, target_path)` descarta o
     `Result` da restauração;
   - `1158`: `let _ = try std.sys.Fs.remove_os(journal_path)` remove o journal
     incondicionalmente, mesmo se a restauração falhou;
   - `1159`: remove `staging_root` e retorna erro.
   Se a restauração falhou, o alvo fica ausente, o backup fica órfão e o journal some — o
   próximo boot não tem como saber que havia um backup para restaurar.
   Observação: `rollback_replacement`/`restore_pending_trees`
   (`apps/daemon/plugin_transaction.blood:111-201`) já fazem certo (`restored_ok` só remove o
   journal em `162-165`; em falha mantém journal e retorna), mas o caminho inline acima não usa
   essa função e mantém a janela.
2. **Crash após restauração e antes de remover journal publicado** (`plugin_transaction.blood:162-165`
   e `plugin_runtime.blood:1513-1601`). O journal publicado tem `install_id` do candidato;
   depois da restauração o alvo contém o `install_id` antigo e o backup não existe mais. Em
   `packages/runtime/plugins/install.blood:302-387`, o estado `Published` + `previous_exists=false`
   + `target_exists=true` + `id_matches=false` cai em `FailAmbiguous` (`362-364`); o adaptador
   retorna erro (`apps/daemon/plugin_runtime.blood:1598-1600`) e `run_daemon_with_ready` recusa
   iniciar (`apps/daemon/main.blood:592-599`).
3. **Backup órfão sem journal nunca é restaurado (lacuna adicional de porte).** O pacote puro
   tem `plugins.reconcile_legacy` (`install.blood:389-401`), mas o reconciliador Blood
   (`plugin_runtime.blood:1513-1615`) só olha journals e stags; não escaneia
   `.*.previous-*` sem journal. Um estado deixado pela janela (1) ou por remoção de journal
   fica perdido indefinidamente porque `discover_plugins` ignora diretórios ocultos
   (`worker.blood:389-400`). No Rust, `reconcile_plugin_installations`
   (`crates/zerodeck-core/src/installer.rs:947-1040`) coleta `parked`, ignora backups
   referenciados por journals e restaura backup único quando o alvo não existe
   (`1020-1038`), exatamente o caso `reconcile_legacy`.

### Provas

Teste 1: `P1-07 startup reconciliation recovers a restored tree beside a stale published journal`.
Monta `plugins/RollbackPlug` com `package.json` 1.0.0, `.zerodeck-install-id=old-install-id`,
sem backup, e journal `.zerodeck-install-RollbackPlug.json` em estado `published` apontando para
candidato `candidate-install-id` e `.previous-crashed`. Chama
`reconcile_plugin_installations` (a mesma função chamada no boot do daemon).

```text
P1-07 restored-tree stale-published journal recovery ok=false result=true
P1-07 REPRODUCED: daemon startup reconciliation rejected an already-restored tree and refused to start: ambiguous plugin install state for `RollbackPlug`: the parked previous tree is missing and the target is not the candidate
```

Teste 2: `P1-07 parked previous tree without journal is not orphaned at startup`. Monta somente
`plugins/.LostPlug.previous-orphaned` (plugin 1.0.0), sem alvo e sem journal, simula a
consequência da janela 1 (journal removido) e chama `reconcile_plugin_installations`.

```text
P1-07 REPRODUCED: parked previous tree without journal stayed orphaned (plugins.reconcile_legacy is never called by startup reconciliation)
```

- A janela (1) foi confirmada por inspeção das linhas 1154-1161: o `Result` da restauração é
  descartado e o journal é removido sem checar; não foi possível forçar deterministicamente
  uma falha de `rename` concorrente no caminho público rodando como root no container sem
  adulterar código de produção, então não foi criado um teste de injeção de falha de `rename`
  para esse ramo específico; os testes cobrem as janelas observáveis (2) e (3). A variante
  equivalente no Rust (`installer.rs:888-896` e `1853-1858`) também descarta o erro do rename
  de restauração (`let _ = fs::rename(backup, final_dest)`) e remove o journal, e o estado
  ambíguo de journal publicado restaurado também existe em Rust (`rollback_unconfirmed`
  `installer.rs:1060-1180`): são defeitos herdados de desenho, não regressões do porte. A
  restauração de backup sem journal, porém, existe em Rust e foi omitida no Blood (regressão
  de porte).

**Veredito: CONFIRMADO.** Todas as três janelas são reais; (1) confirmada por código (sem
teste de injeção de rename sob root), (2) e (3) reproduzidas com teste determinístico.

---

## Riscos que a revisão não viu

- **Startup do daemon também é sequencial e bloqueante**: `apps/daemon/main.blood:680-708`
  chama `spawn_plugin_worker` para todos os plugins antes de abrir o listener e escrever
  `READY`. Um plugin lento/defeituoso atrasa o boot em até 10 s por plugin (ou 10 s de timeout
  se o worker nunca responder), e o `sd_notify("READY=1")` só ocorre depois de todos. P1-05
  cobre a reconciliação em runtime, mas o mesmo `spawn_plugin_worker` síncrono agrava o boot.
- **Reconciliação chamada a cada volta do reactor com `plugin_mutation_dirty`/`reload_pending`**:
  `main.blood:837-845` processa WS e logo chama `poll_workers` + `reconcile_plugin_workers_at`;
  enquanto um `spawn_plugin_worker` espera READY, nem `server.step()`, nem WS, nem
  `/healthz`, nem persistência de settings, nem watch de hot reload rodam. O timeout de 10 s
  por worker é multiplicativo por quantidade de plugins em recuperação.
- **Rollback de instalação também respawna worker de forma síncrona**:
  `apps/daemon/plugin_transaction.blood:174-195` (`rollback_replacement`) chama
  `spawn_plugin_worker` dentro do caminho de erro do `loader/install_plugin` já bloqueante; um
  upgrade que falha pode somar o tempo do candidato + rollback + respawn do antigo no mesmo
  congelamento.
- **`spawn_native_worker` usa sleep fixo de 250 ms hardcoded** (`worker.blood:1357`) e a
  constante `NATIVE_READINESS_NS` (`worker.blood:19`) está morta. Além de bloquear, qualquer
  ajuste futuro no valor da constante não tem efeito até alguém substituir o literal.
- **Bufferização dupla no archive e memória por entrada**: o download remoto do ZIP cria
  `content` e depois `raw_content` copiando tudo de novo (`plugin_runtime.blood:901-929`);
  com o teto de 128 MiB isso pode custar ~256 MiB só no arquivo comprimido, antes da extração.
  A extração também carrega cada entrada inteira em `Vec<u8>` (`436-454`, `508-524`), até 64
  MiB por entrada, e o `remote_binary` mantém até 256 MiB em `Vec<u8>` (`741-765`). Em
  instalações concorrentes/arquivos grandes o daemon pode ser morto por OOM (o teste P1-04
  verificou apenas 624 bytes; não mediu RSS).
- **`allow_unverified_installs` e `user_confirmed` não protegem contra a troca in-place**:
  quando o SHA-256 não é comparado (`allow_unverified` em `plugin_runtime.blood:91-103,857,946`
  ou `user_confirmed` local), a única verificação é o CRC do ZIP. O teste P1-06 mantém o CRC
  igual de propósito; um ataque real pode recomputar CRC/estrutura num ZIP inteiro e, mesmo
  com hash esperado, trocar payload por um de mesma CRC ou explorar a janela maior durante a
  extração em si (o `VerifiedArchive` não guarda cópia imutável).
- **`sha256_file_hex` continua exposto e repete o mesmo padrão** (`plugin_runtime.blood:392-400`):
  abre, hasheia e fecha; qualquer chamador que use o digest para decidir algo sobre o caminho
  depois disso está sujeito à troca de caminho/inode.
- **`uninstall_plugin_managed` apaga journal/backups antes de remover o alvo**
  (`plugin_runtime.blood:1306-1320`): se o `remove_tree` do alvo falhar depois de já ter
  removido o journal e os `.previous-*`, sobra um alvo parcial/sem trilha de recuperação. Não
  é coberto por P1-07, mas é a mesma classe de risky ordering.
- **`reconcile_plugin_installations` limpa staging/`download-` só no fim e ignora erros de
  remoção de backups confirmados** (`plugin_runtime.blood:1559-1600`): um journal confirmado
  cuja remoção do backup falha é reportado como sucesso e o backup pode permanecer; no estado
  atual o próximo boot tenta de novo (porque o journal só é removido depois do backup), mas
  se o `remove_path_quiet` do journal falhar após backup removido, o journal confirmado fica
  para trás e é idempotente — apenas ruído, porém não há teste para falha de remoção.
- **Backups órfãos sem journal e o `reconcile_legacy` puro**: o pacote `plugins` já tem a
  decisão pura (`reconcile_legacy` em `install.blood:389-401` e testes em
  `plugins_tests.blood:204-208`), mas nenhum código de produção a chama
  (`grep` só encontra definição/testes). Além de P1-07, qualquer remoção/renomeação antiga de
  `loader` que deixe `.*.previous-*` fica permanentemente invisível para descoberta.
