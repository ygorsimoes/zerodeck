# Validação independente — wave 3, ciclo de vida transacional de plugins (W3-2.4, W3-2.5, W3-2.6, W3-2.9)

## Escopo e método

- Base validada: branch `refactor/zerodeck-blood`, head `45aee7e` (PR #127). Referência Rust: `origin/main`.
- Nenhum código de produção foi alterado. Foram adicionados apenas o arquivo de testes
  `apps/daemon/plugin_lifecycle_tests.blood` e este relatório.
- Toolchain e execução exclusivamente em Docker, com a imagem `zerodeck-blood-dev:0.0.22-verify` e
  cache em `/root/.cache/blood` (monte do host); os testes usam `/var/tmp` para diretórios
  temporários.
- Comando base de verificação executado na raiz do worktree:

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace zerodeck-blood-dev:0.0.22-verify \
  sh -lc 'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1;
  blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -5'
```

- `blood check` terminou em `ok: check`.
- Os cinco testes novos codificam o comportamento corrigido e **falham de propósito no estado
  atual**; as saídas reais estão abaixo. O resumo do `blood test --engine native` foi:

```text
listed=0 picked=688 executed=688 passed=681 failed=7 skipped=0 refused=0
```

  Duas falhas do total são timeouts de 30 s em testes pré-existentes de
  `controller.backup and restore...` (`roundtrip over 10000 entries` e `stream a file larger than
  64 MiB with bounded memory`), fora do escopo; ambas passaram ao serem reexecutadas
  isoladamente com `--timeout=...=60` (`listed=0 picked=1 executed=1 passed=1 failed=0` cada). As
  cinco falhas restantes são exatamente os testes de regressão abaixo.

### Testes criados

Todos em `apps/daemon/plugin_lifecycle_tests.blood` (novo; descoberto automaticamente pelo
`blood test`, sem alteração em `package.blood`):

1. `W3-2.4 reconciliation restarts worker when catalog revision changes in same directory`
2. `W3-2.5 failed upgrade backend startup rolls back to previous plugin tree`
3. `W3-2.6 in-flight plugin call times out and releases pending execution resources after 60s`
4. `W3-2.9 dead worker triggers automatic reconciliation without catalog mutation`
5. `W3-2.9 repeated worker crashes trip backoff or crash-loop circuit breaker`

### Resumo dos vereditos

| Achado | Veredito | Regressão vs `origin/main`? |
|---|---|---|
| W3-2.4 — atualização mantém worker antigo | **CONFIRMADO** | Sim (lacuna de porte em relação ao Rust) |
| W3-2.5 — instalação confirma antes de readiness | **CONFIRMADO** | Sim (lacuna de porte em relação ao Rust e ao ADR 0001) |
| W3-2.6 — chamadas de plugin sem timeout real | **CONFIRMADO** (com nuance sobre o cache) | Sim (lacuna de porte em relação ao ADR 0002) |
| W3-2.9 — recuperação automática de workers incompleta | **CONFIRMADO** | Sim (lacuna de porte em relação ao supervisor Rust) |

---

## W3-2.4 — atualização de plugin pode manter o processo antigo

### Localização e comportamento atual

- `apps/daemon/plugin_runtime.blood:203-218` (`replace_plugin_entry`) troca a entrada do catálogo
  e liga `plugin_mutation_dirty = true`, mas só substitui o `DiscoveredPlugin`; não interage com a
  tabela de workers.
- `apps/daemon/plugin_runtime.blood:940-970` conclui a instalação, marca o catálogo e devolve
  sucesso; não para o worker antigo nem exige um worker novo.
- `apps/daemon/plugin_reconcile.blood:61-83`: o reconciliador só para um worker se ele estiver
  `dead`, se houver reload explícito, se o plugin sumir do catálogo, se `p.directory != directory`
  ou se `plugin_should_run` passar a ser falso. **Nunca compara `info.revision`/`version`/digest**
  com a entrada recém-instalada.
- `apps/daemon/plugin_reconcile.blood:33-40,91-92`: `worker_present` considera o worker vivo pelo
  **nome**, então o worker antigo no mesmo diretório bloqueia o spawn do novo.
- `apps/daemon/worker.blood:15-36` define `DiscoveredPlugin.revision`; `worker.blood:595-621,680-693`
  copia o `DiscoveredPlugin` para `PluginWorker.info` (portanto `info.revision` existe no daemon),
  mas **não transporta revision/version/digest ao processo Python** por CLI nem por variável de
  ambiente; o host Python só recebe entrypoint, nome, geração, api_version e diretórios/ambiente.
  A comparação necessária é daemon-side, em `info.revision`/`version`, e hoje ela não existe.

### Comparação com `origin/main`

No Rust, `install_plugin` para o worker ativo da versão anterior antes do swap
(`crates/zerodeck-core/src/manager.rs:611-619`), faz o commit mantendo o backup, e só conclui
depois de `spawn_checked_ready` (`manager.rs:621-658,1161-1177`). O `reload_plugin` também trata
`metadata_changed = refreshed != existing` e reinicia o worker com o spec atualizado
(`manager.rs:474-557`). O teste Rust `reinstall_of_the_same_version_reports_a_new_revision`
verifica que o mesmo `1.0.0` com archive diferente produz nova revisão e executa o código novo.
No Blood o reload explícito funciona por algum caminho, mas o fluxo de instalação/atualização
deixa o processo antigo rodando quando nome e diretório não mudam — uma regressão funcional em
relação ao oráculo Rust.

### Teste e saída real

Teste: `W3-2.4 reconciliation restarts worker when catalog revision changes in same directory`.

Ele monta um worker fake vivo com `info.revision = aaaa...`, um catálogo com o mesmo nome e
diretório e `revision = bbbb...`, liga `plugin_mutation_dirty`, chama
`reconcile_plugin_workers` e exige que o worker resultante tenha a revisão nova.

```text
daemon.W3-2.4 reconciliation restarts worker when catalog revision changes in same directory (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.4 reconciliation restarts worker when catalog revision changes in same directory#6714e0b046ee (apps/daemon/plugin_lifecycle_tests.blood:301)
worker kept stale revision `aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa` after catalog changed to `bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb` in the same directory
```

Veredito: **CONFIRMADO**. Frontend/arquivos/manifesto novos com worker antigo em execução e
retorno de sucesso; `revision`/`version` existe no worker em memória, mas não é transportado ao
worker Python nem comparado pelo reconciliador.

---

## W3-2.5 — atualização confirmada antes do worker novo estar saudável

### Localização e comportamento atual

- `apps/daemon/plugin_runtime.blood:940-962`: depois de renomear o candidato para o lugar
  (`swap`), grava o journal `published`, avança imediatamente para `on_confirmed` e chama
  `write_journal` com o estado confirmado. **O resultado de `write_journal` é descartado**
  (`let _ = write_journal(journal_path.clone(), confirmed.clone())` na linha 957).
- Em seguida remove o backup da versão anterior (linhas 958-959), remove o journal (linha 961) e
  só depois descobre o plugin no diretório e atualiza o catálogo (linhas 964-970). Não há parada
  do worker antigo, spawn do candidato, espera de readiness, confirmação condicionada a
  readiness, nem rollback para a árvore anterior.
- `plugins.on_published`/`on_confirmed` em `packages/runtime/plugins/install.blood:262-290` são
  apenas transições puras de journal; a máquina pura de recuperação existe
  (`recover`/`action`), mas não existe máquina transacional de runtime ligando
  instalar → parar worker → publicar mantendo backup → iniciar/aguardar readiness → confirmar
  journal/remover backup ou restaurar versão e worker.

### Comparação com `origin/main`

O Rust faz exatamente o fluxo transacional:

- `crates/zerodeck-core/src/manager.rs:611-619`: para o worker anterior ativo.
- `manager.rs:621-658`: `commit_and_discover` mantém `PendingReplacement`; só depois de
  `spawn_checked_ready(&discovered)` (`manager.rs:627-632,1161-1177`) chama `pending.confirm()`
  (linha 636). Se `wait_ready` falhar, chama `restore_replaced_plugin`
  (`manager.rs:725-760`) que faz rollback, redescobre a árvore anterior e reinicia o worker
  antigo. Se a gravação do journal confirmado falhar, `restore_after_failed_confirmation`
  (`manager.rs:763-792`) restaura inventário e worker; `PendingReplacement::confirm`
  (`crates/zerodeck-core/src/installer.rs:739-769`) desmarca `finalized` para o `Drop` fazer
  rollback quando o journal não foi gravado.
- O ADR `docs/architecture/adr/0001-confirmed-plugin-updates.md` documenta explicitamente que a
  confirmação durável precede a remoção do backup e que falha de confirmação restaura a árvore
  anterior.

### Teste e saída real

Teste: `W3-2.5 failed upgrade backend startup rolls back to previous plugin tree`.

Ele instala um plugin local v1 `1.0.0`, depois tenta atualizar para `2.0.0` cujo `main.py` faz
`raise RuntimeError('v2 cannot start')` no import. Exige que o upgrade retorne erro, mantenha a
versão `1.0.0` no catálogo e na árvore, sem backup estacionado nem journal.

```text
daemon.W3-2.5 failed upgrade backend startup rolls back to previous plugin tree (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.5 failed upgrade backend startup rolls back to previous plugin tree#1de7e24fd9b7 (apps/daemon/plugin_lifecycle_tests.blood:368)
upgrade confirmed before backend readiness and returned success: {"name":"ValidationInstall","directory":"ValidationInstall","version":"2.0.0","sha256":"2d1a365b2976f391798292e1ebf7d3d079d5e99c1fbe37091e3b26bd55899834","replaced_existing":true}
```

Veredito: **CONFIRMADO**. O upgrade retornou sucesso para um backend que nem inicia; a confirmação
foi gravada (com resultado ignorado) antes de qualquer readiness e o backup já não existe.

---

## W3-2.6 — sem timeout real nas chamadas de plugin

### Localização e comportamento atual

- `apps/daemon/dispatch.blood:124-134`: `PendingCall` tem `ipc_id`, `plugin_name`, `method_name`,
  `args_json`, `key`, `subscribers` e `legacy`; **não tem deadline nem `admitted_at`**.
- `dispatch.blood:552-577`: tanto a chamada admitida sem permissão (ficando com `ipc_id = ""`, na
  fila) quanto a chamada executando criam `PendingCall` sem registrar prazo.
- `dispatch.blood:609-631`: `promote_waiting` promove FIFO quando há permissão; não expira fila.
- `dispatch.blood:665-706` (`complete_ipc`) e `708-744` (`fail_ipc`) só removem a chamada quando há
  resposta IPC ou falha explícita; não há varredura temporal. `discard_plugin_calls`
  (`dispatch.blood:747-768`) só roda na morte do worker.
- `apps/daemon/main.blood:225-250`: `poll_workers` processa respostas e marca chamadas de worker
  morto; não verifica deadline de chamada pendente. O loop principal (`main.blood:660-663`) passa
  `now_ns` para `poll_workers`, mas nenhum caminho usa esse relógio para expirar chamadas.
- `packages/runtime/replay/cache.blood:16,90,350,363`: entradas `InFlight` nunca expiram nem são
  evictadas por capacidade. Aqui há uma nuance importante: no Rust o cache de replay **também**
  não expira `InFlight` por TTL (`crates/zerodeck-server/src/ws_sync.rs:160-186,321-325`); o que
  expira lá é o orçamento de execução/chamada, que faz a chamada concluir (e liberar permissão e
  waiter) dentro do prazo. No Blood falta esse deadline por chamada, então `InFlight` fica preso
  para sempre.

### Comparação com `origin/main`

- `crates/zerodeck-server/src/state.rs:112-113`: `rpc_timeout = 60 s` e `install_timeout = 30 min`.
- `crates/zerodeck-server/src/ws/socket.rs:299-309`: escolhe orçamento por rota (instalação/
  desinstalação 30 min; check/plan têm mínimos próprios; demais 60 s). `spawn_ws_call`
  (`socket.rs:327-436`) cria `deadline` e devolve `CallTimeoutError` quando o prazo estoura,
  inclusive para aquisição de slot global/por conexão, espera por resposta e mutações (a mutação
  pode continuar rodando, mas o waiter é destacado e o recurso é liberado).
- `crates/zerodeck-plugin-host/src/supervisor.rs:100-114`: `call_timeout = 60 s`,
  `startup_timeout = 15 s`, `max_concurrent_calls = 16`, `max_queued_call_bytes = 8 MiB`.
  `ManagedPlugin::call_method` (`supervisor.rs:591-690`) aplica `deadline` ao slot do plugin, à
  espera do worker ativo, à reserva de bytes do IPC, ao envio da linha e à resposta; o
  `PendingWaiterGuard` (`supervisor.rs:348-359`) remove o waiter em qualquer saída, inclusive
  cancelamento, e libera o orçamento de bytes. O ADR
  `docs/architecture/adr/0002-bounded-plugin-calls.md` descreve o orçamento end-to-end.
- O Blood não tem timeout de chamada de plugin, nem deadline para chamada na fila, nem orçamento
  por plugin; a chamada e o `PendingCall` podem reservar permissões (`conn_executing`/
  `global_executing`) e `conn_waiting` indefinidamente.

### Teste e saída real

Teste: `W3-2.6 in-flight plugin call times out and releases pending execution resources after 60s`.

Ele usa `CallCoordinator.with_limits(... max_executing=1 ...)`, admite uma chamada de plugin com
permissão (entregue a um worker fake que não responde) e uma segunda chamada na fila (`Queued`).
Em `t = 61 s`, chama `poll_workers(..., now_ns)` e o caminho de admissão com o relógio avançado,
e exige que `pending`, `in_flight`, `conn_executing`, `global_executing` e `conn_waiting`
retornem a zero.

```text
daemon.W3-2.6 in-flight plugin call times out and releases pending execution resources after 60s (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.6 in-flight plugin call times out and releases pending execution resources after 60s#6c7bbbf4054c (apps/daemon/plugin_lifecycle_tests.blood:501)
call still wedged after 61s: pending=2 in_flight=2 conn_executing=1 global_executing=1 conn_waiting=1
```

Veredito: **CONFIRMADO** (com a nuance de que o TTL de `InFlight` no cache de replay não deve
ser alterado de forma isolada). Um plugin que não responde mantém a chamada em execução, a
chamada enfileirada e a permissão global/por conexão reservadas indefinidamente, sem
`CallTimeoutError` nem limpeza.

---

## W3-2.9 — recuperação automática de workers incompleta

### Localização e comportamento atual

- `apps/daemon/plugin_reconcile.blood:61-63`: `reconcile_plugin_workers` retorna imediatamente se
  `!coord.plugin_mutation_dirty && coord.plugin_reload_pending.len() == 0`. Não olha se há worker
  morto ou ausente.
- `apps/daemon/main.blood:243-249`: quando `poll_workers` observa a transição vivo → morto, apenas
  descarta as chamadas pendentes daquele plugin; não marca `plugin_mutation_dirty`, não agenda
  reload/reconciliação e não registra tentativa de crash. A chamada seguinte a
  `reconcile_plugin_workers` (`main.blood:662`) cai no retorno antecipado.
- `apps/daemon/plugin_reconcile.blood:64-105`: mesmo quando há mutação/reload, o reconciliador
  remove o worker morto e tenta `spawn_plugin_worker` uma vez; em falha chama
  `plugin_failure_set` (`plugin_runtime.blood:1145-1155`), mas não há contagem de tentativas,
  janela de crashes, backoff, estado `BackingOff`/`Failed` de crash loop, nem retry automático.
  `wire_plugin_state`/`PluginWorker.health` até reconhecem `"backing_off"`/`"failed"`, mas nada
  no reconciliador produz esses estados.
- O `plugin_generation` é apenas um contador monotônico incrementado antes de cada tentativa de
  spawn; não há limite de tentativas nem tempo mínimo entre elas.

### Comparação com `origin/main`

O supervisor Rust mantém um loop por plugin (`crates/zerodeck-plugin-host/src/supervisor.rs:755-838`)
que reinicia automaticamente após saída inesperada. `handle_worker_exit`
(`supervisor.rs:846-890`) contabiliza falhas de startup, registra o motivo e chama
`handle_unexpected_exit` (`supervisor.rs:955-986`), que:

- limpa o histórico/backoff se o worker ficou estável por `stability_window` (30 s);
- mantém `recent_crashes` dentro de `crash_window` (60 s) e admite no máximo
  `max_crashes_in_window = 5` (`SupervisorConfig::default`, `supervisor.rs:100-114`);
- ao atingir o limite, coloca o plugin em `PluginState::Failed` e para de reiniciar (circuit
  breaker de crash loop);
- caso contrário coloca `PluginState::BackingOff`, espera `initial_backoff` (1 s) dobrando até
  `max_backoff` (30 s) e tenta de novo.

O manager Rust também restaura/reinicia o plugin anterior em falhas de instalação
(`manager.rs:725-792`) e o próprio supervisor não perde chamadas pendentes: `fail_pending_calls`
é chamado ao sair (`supervisor.rs:823`). O Blood não tem equivalente: worker morto fica parado até
uma mutação/reload manual, e não há backoff nem circuito de crash loop.

### Testes e saídas reais

Teste 1: `W3-2.9 dead worker triggers automatic reconciliation without catalog mutation`.
Monta um worker `dead = true` e um catálogo com o plugin habilitado, sem mutação/reload, e chama
`reconcile_plugin_workers`; exige tentativa de reconciliação (geração incrementada ou falha
registrada) e remoção do worker morto da tabela.

```text
daemon.W3-2.9 dead worker triggers automatic reconciliation without catalog mutation (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.9 dead worker triggers automatic reconciliation without catalog mutation#31f2b656f22c (apps/daemon/plugin_lifecycle_tests.blood:549)
reconciliation returned early for a dead worker with no catalog mutation: generation=0 failure=<none> workers=1
```

Teste 2: `W3-2.9 repeated worker crashes trip backoff or crash-loop circuit breaker`.
Simula dez transições vivo → morto em sequência, marcando `plugin_mutation_dirty` a cada rodada
para forçar o caminho de reconciliação do código atual, e conta as tentativas de spawn pelo
`plugin_generation`; exige que o circuito/backoff pare antes de dez tentativas.

```text
daemon.W3-2.9 repeated worker crashes trip backoff or crash-loop circuit breaker (depth 0, Direct) native
  fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.9 repeated worker crashes trip backoff or crash-loop circuit breaker#d35ac6813275 (apps/daemon/plugin_lifecycle_tests.blood:612)
no crash-loop breaker: 10 rapid worker crashes caused 10 spawn attempts
```

Veredito: **CONFIRMADO**. A reconciliação retorna cedo sem mutação; morte inesperada não aciona
recuperação; e, quando forçada, não há backoff, limite de tentativas nem tratamento de crash loop.

---

## Riscos que a revisão não viu

1. **Falha ignorada da gravação do journal `confirmed` pode tornar o daemon não inicializável**
   (`apps/daemon/plugin_runtime.blood:953-961`): o resultado de `write_journal` é descartado, o
   backup é removido e o journal é apagado. Se a gravação de `confirmed` falhar e o journal
   `published` antigo permanecer em disco (ou um estado intermediário ficar durável), o próximo
   boot executa `reconcile_plugin_installations`:
   `recover` vê `Published`, `target_install_id` igual ao candidato e `previous_exists = false`,
   retornando `FailAmbiguous` ("parked previous tree is missing beside an unconfirmed candidate")
   — e `apps/daemon/main.blood:437-442` trata qualquer erro de reconciliação como fatal. O ADR
   0001 exige que falha na gravação do `confirmed` faça rollback imediato, não sucesso com
   journal ambíguo.

2. **A remoção silenciosa de backup/journal também perde o rastro para recuperação de falhas**
   (`plugin_runtime.blood:958-961`): `remove_path_quiet` ignora erros de remoção do backup e do
   journal. Se um journal `confirmed` ficar para trás porque a remoção falhou, a próxima
   inicialização tenta limpar de novo (ok); mas se o backup for removido antes de o journal
   confirmado ser durável e o processo morrer, o próximo boot cai no mesmo `FailAmbiguous` acima.
   A ordem atual (confirmar → remover backup → remover journal) sem verificar a escrita do
   journal não garante a invariante de recuperação.

3. **Timeout de plugin não pode ser implementado apenas expirando `InFlight` no `ReplayCache`**
   (`packages/runtime/replay/cache.blood:16,90`): o Rust deliberadamente mantém entradas
   `InFlight` no cache para que uma mutação que continua executando possa ser reconciliada por
   `FULL_SYNC` (`ws_sync.rs:160-186,321-325`; ADR 0002 diz que um timeout não deve abortar nem
   reexecutar a mutação). É preciso um prazo daemon-side que destaque waiters, devolva
   `CallTimeoutError` ao chamador e libere permissões/bytes quando a execução subjacente
   terminar, preservando a entrada para reconciliação; expirar `InFlight` no cache apagaria o
   resultado de mutações ainda vivas e quebraria a regra at-most-once do `FULL_SYNC`. Também é
   preciso separar o orçamento de 60 s de plugin do orçamento de 30 min de instalação/
   desinstalação (hoje `apps/daemon/ws_routes.blood` e `dispatch.blood` não têm nenhum dos dois
   para chamadas de plugin, apenas o limite global de admissão do replay).

4. **Sem orçamento por plugin e sem limite de linha/bytes no IPC do daemon**: o Rust limita 16
   chamadas concorrentes por plugin, 8 MiB de bytes pendentes por plugin e 4 MiB por linha IPC
   (`SupervisorConfig::default`, `supervisor.rs:100-114,632-646`). No Blood,
   `PluginWorker.enqueue_call` (`apps/daemon/worker.blood:760-780`) só empilha em `tx_buf` sem
   teto de linha/bytes e o daemon não tem contador por plugin; adicionar apenas timeout de 60 s
   ainda deixa memória/CPU ilimitadas durante a janela de 60 s e permite que um plugin ocupe
   todas as 256 permissões globais.

5. **`on_disconnect` mantém `PendingCall` sem deadline e sem waiter** (`apps/daemon/dispatch.blood:650-663`):
   o comportamento de manter mutações vivas é intencional, mas sem deadline cada desconexão de
   cliente com chamada em execução deixa o registro (e a permissão) para sempre, mesmo que
   ninguém possa reconciliar por `FULL_SYNC`; o timeout end-to-end também precisa cobrir esse
   caso e impedir acúmulo em `coord.pending`.

6. **Recuperação de worker não preserva o motivo/estado de falha para o inventário nem reenvia
   falhas de startup** (`apps/daemon/plugin_reconcile.blood:33-40`, `main.blood:243-249`):
   `poll_workers` descarta chamadas mas não registra a morte como falha (`plugin_failures` fica
   vazio até um `spawn_plugin_worker` falhar em uma reconciliação forçada); após a morte, o
   inventário pode mostrar `Stopped`/`Running` inconsistente, e a tentativa inicial de spawn em
   `main.blood:525-545` também é única, sem retry. Um crash loop hoje não é distinguível de um
   plugin desabilitado/parado na API, e o estado `BackingOff` já previsto no protocolo nunca é
   emitido pelo daemon Blood.

7. **Reconciliação usa nome como chave de worker e ignora mudanças de versão do manifesto na
   mesma revisão de archive** (`plugin_reconcile.blood:64-92`): além do digest, mudanças de
   `version`, `entrypoint`, `api_version` ou `flags` no mesmo diretório também não derrubam o
   worker. O teste cobre o digest/revision, mas a comparação correta precisa considerar os campos
   relevantes do `DiscoveredPlugin` (ou comparar o descritor inteiro, como o `metadata_changed`
   do Rust em `manager.rs:474-477`). O worker Python também não recebe `revision`/`version`
   (`worker.blood:609-633`), então um backend não consegue se auto-identificar.
