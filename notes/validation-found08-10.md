# Validação independente — achados 08, 09 e 10

Data: 2026-12-22

Escopo: provar/refutar os achados 08 (IPC não finito), 09 (cancelamento de mutação admitida) e
10 (instalação confirmada tratada como falha), sem alterar código de produção. Todos os comandos
Rust/Python foram executados dentro do container `dev` via
`docker compose --profile dev run --rm --no-deps -T dev ...`. Aplicou-se também
`cargo fmt --all`, `cargo fmt --all -- --check`, `ruff check --no-cache` e `pyright --project
hosts/python` (0 erros/avisos). Nenhuma alteração de produção foi feita.

## Resumo dos vereditos

| Achado | Veredito | Evidência principal |
| --- | --- | --- |
| 08 — não finitos no IPC | **CONFIRMADO** | Worker Python real retorna `NaN`/`Infinity`/`-Infinity`; host descarta a linha e as 4 chamadas expiram em ~2,002 s (`CallTimeout`), enquanto `echo` seguinte responde `"still-alive"`. Eventos via `send_json` também aceitam não finitos. |
| 09 — cancelamento de mutação admitida | **CONFIRMADO** | Timeout do WebSocket cancela `dispatch_call`/`persist_settings`; `spawn_blocking` continua e grava `loader.json`, mas `apply` em memória nunca roda. Teste real via WS recebe `CallTimeoutError`, disco tem o valor, memória fica `Null`. |
| 10 — instalação confirmada tratada como falha | **CONFIRMADO** | `PendingReplacement::confirm` grava `confirmed`, falha ao remover a árvore anterior e retorna `Err`; manager converte isso em falha de instalação. Teste direto e via `PluginManager` comprovam alvo v2 + journal `confirmed` com retorno de erro. O ramo `previous=None` (primeira instalação) perde a entrada em memória por leitura de código (linhas 742–753). |

---

## Achado 08 — valor não finito transforma erro de serialização em timeout

### Código localizado

- `hosts/python/zerodeck_py_host/runner.py:265-277`: `json.dumps(response, ensure_ascii=False)`
  sem `allow_nan=False`. O `except` só captura `TypeError`/`ValueError`; `NaN`/`Infinity` são
  aceitos por padrão e viram literais inválidos em JSON.
- `hosts/python/zerodeck_py_host/ipc.py:61-65`: `JsonLineTransport.send_json` também usa
  `json.dumps` permissivo; é o caminho de `decky.emit(...)` (eventos, `type: 2`).
- `crates/zerodeck-protocol/src/ipc.rs:163-164`: `PluginIpcFromWorker::from_json_str` exige
  `serde_json::from_str`, que rejeita `NaN`/`Infinity`/`-Infinity`.
- `crates/zerodeck-plugin-host/src/supervisor.rs:1800-1802`: a linha malformada só gera
  `warn!("ignored malformed IPC line")`; o waiter correspondente permanece pendente até o
  `CallTimeout` da chamada.

### Saída real — respostas do runner Python

Comando:

```bash
docker compose --profile dev run --rm --no-deps -T dev env PYTHONDONTWRITEBYTECODE=1 \
  PYTHONPATH=hosts/python python3 hosts/python/tests/test_runner.py \
  SyncMainLifecycleTests.test_non_finite_result_returns_valid_json_error_with_original_id -v
```

Saída (trecho):

```text
AssertionError: ... nan emitted a non-JSON IPC line (non-finite JSON constant: NaN): '{"type": 1, "id": "non-finite-nan", "success": true, "res": NaN}'
pos_inf emitted a non-JSON IPC line (non-finite JSON constant: Infinity): '{"type": 1, "id": "non-finite-pos_inf", "success": true, "res": Infinity}'
neg_inf emitted a non-JSON IPC line (non-finite JSON constant: -Infinity): '{"type": 1, "id": "non-finite-neg_inf", "success": true, "res": -Infinity}'
nested emitted a non-JSON IPC line (non-finite JSON constant: NaN): '{"type": 1, "id": "non-finite-nested", "success": true, "res": {"items": [1, {"value": NaN}], "inf": Infinity}}'
FAILED (failures=1)
```

O teste também chama `echo` depois dos quatro casos; a falha não incluiu erro de `echo`, e o
worker continuou funcional.

### Saída real — eventos (`send_json`)

Comando:

```bash
docker compose --profile dev run --rm --no-deps -T dev env PYTHONDONTWRITEBYTECODE=1 \
  PYTHONPATH=hosts/python python3 hosts/python/tests/test_ipc.py \
  JsonLineTransportConcurrencyTests.test_send_json_rejects_non_finite_values_without_writing -v
```

Saída (trecho):

```text
test_send_json_rejects_non_finite_values_without_writing ... 
  ... (payload={'type': 2, 'event': 'tick', 'args': [nan]}) ... FAIL
  ... (payload={'type': 2, 'event': 'tick', 'args': [inf]}) ... FAIL
  ... (payload={'type': 2, 'event': 'tick', 'args': [-inf]}) ... FAIL
  ... (payload={'type': 2, 'event': 'nested', 'args': [{'values': [1, nan]}]}) ... FAIL
AssertionError: ValueError not raised
Ran 1 test in 0.012s
FAILED (failures=4)
```

### Saída real — worker Python real pelo host/supervisor (Rust)

Teste `non_finite_python_results_must_not_time_out_the_ipc_call` em
`crates/zerodeck-core/tests/validation_findings.rs`: sobe `PluginManager` real com
`python3` e `SupervisorConfig { call_timeout: 2s }`, cria plugin com `nan`, `pos_inf`, `neg_inf`,
`nested` e `echo`, e chama os quatro primeiros concorrentemente.

```text
thread 'non_finite_python_results_must_not_time_out_the_ipc_call' panicked at
crates/zerodeck-core/tests/validation_findings.rs:226:5:
elapsed=2.002563053s; timeout configured as 2s; echo=Ok(String("still-alive")); failures:
nan: expected immediate JSON serialization error, got Err(Host(CallTimeout { method: "nan", timeout: 2s }))
pos_inf: expected immediate JSON serialization error, got Err(Host(CallTimeout { method: "pos_inf", timeout: 2s }))
neg_inf: expected immediate JSON serialization error, got Err(Host(CallTimeout { method: "neg_inf", timeout: 2s }))
nested: expected immediate JSON serialization error, got Err(Host(CallTimeout { method: "nested", timeout: 2s }))
test result: FAILED. ...
```

Isso reproduz exatamente o cenário alegado: ~2,001/2,002 s de timeout, linha malformada
ignorada, `echo` seguinte respondendo normalmente.

### Veredito do achado 08

**CONFIRMADO** (respostas não finitas, aninhadas, `Infinity`/`-Infinity`, eventos e timeout
consequente com worker ainda funcional). A correção proposta (`allow_nan=False` em respostas e
eventos, fallback de erro preservando `id`, incluindo o `json.dumps` do próprio fallback) endereça
a causa raiz. O fallback atual já usa `response["id"]`, mas não é alcançado para não finitos
porque `json.dumps` não levanta erro sem `allow_nan=False`.

---

## Achado 09 — cancelamento de operações que já alteraram o disco

### Código localizado

- `crates/zerodeck-server/src/ws/socket.rs:289-318`: o prazo `rpc_timeout`/`install_timeout` é
  aplicado com `tokio::time::timeout_at(deadline, exec)` em volta de toda a execução
  (`dispatch_call`). Ao expirar, o future é descartado, cancelando a operação em andamento.
- `crates/zerodeck-core/src/manager.rs:1266-1290`: o próprio comentário diz que
  `persist_settings` não é cancel-safe: `pending.write()` roda em `run_blocking`; se o future for
  dropado durante o `await`, o arquivo fica com os valores novos e `apply(pending)` (linha 1288)
  nunca executa.
- `crates/zerodeck-core/src/blocking.rs:9-19`: `run_blocking` usa `spawn_blocking`; descartar o
  `JoinHandle` não aborta a tarefa de blocking pool.
- `crates/zerodeck-core/src/manager.rs:1292-1340` e chamadas de `enable_plugin`,
  `disable_plugin`, `set_plugin_order`, `strip_plugin_from_loader_settings`: todas usam
  `persist_settings` e herdam o mesmo problema.

### Saída real — cancelamento direto no ponto de `persist_settings`

Teste `cancelled_admitted_setting_write_must_keep_disk_and_memory_consistent` em
`crates/zerodeck-core/tests/validation_findings.rs`: faz o primeiro poll de `set_setting`, dropa o
future (como o timeout do socket) e espera o `spawn_blocking` gravar em disco.

```text
thread 'cancelled_admitted_setting_write_must_keep_disk_and_memory_consistent' panicked at
crates/zerodeck-core/tests/validation_findings.rs:289:5:
assertion `left == right` failed: loader.json was updated on disk after cancellation, but in-memory settings stayed stale
  left: Null
 right: String("persisted")
test result: FAILED. ...
```

### Saída real — caminho real do WebSocket

Teste `ws_set_setting_timeout_must_not_cancel_an_admitted_disk_mutation` em
`crates/zerodeck-server/tests/validation_findings.rs`: servidor real com
`ServerConfig { rpc_timeout: 1ms }`, `loader.json` grande para o write atravessar o deadline,
chamada `loader/set_setting` por WebSocket real.

```text
thread 'ws_set_setting_timeout_must_not_cancel_an_admitted_disk_mutation' panicked at
crates/zerodeck-server/tests/validation_findings.rs:157:5:
assertion `left == right` failed: WebSocket timeout cancelled the admitted mutation after its blocking write;
reply={"error":{"error":"call `loader/set_setting` did not finish within 1ms","name":"CallTimeoutError","traceback":null},"id":1,"type":-1},
disk was updated but memory stayed null
  left: Null
 right: String("persisted")
test result: FAILED. ...
```

### Veredito do achado 09

**CONFIRMADO** — o timeout do cliente cancela a future admitida; o write em `spawn_blocking`
continua e altera o disco, enquanto a aplicação em memória e o retorno de sucesso se perdem. A
correção proposta (separar prazo de espera do cliente da conclusão de mutação admitida; tarefa
dona do lock e do resultado até confirmar/reverter) ataca diretamente a causa.

---

## Achado 10 — instalação confirmada tratada como falha

### Código localizado

- `crates/zerodeck-core/src/installer.rs:734-760` (`PendingReplacement::confirm`): grava o
  journal `Confirmed` (748), marca `self.finalized = true` (735) e só então remove a árvore
  anterior (756–757) e o journal (759). Se a limpeza falhar, retorna `Err`; como `finalized` já é
  `true`, o `Drop` (linhas 780–800) não faz rollback.
- `crates/zerodeck-core/src/manager.rs:614-630`: qualquer `Err` de `pending.confirm()` chama
  `restore_after_failed_confirmation` e retorna `Err(err)` ao chamador, tratando a instalação já
  confirmada como falha.
- `crates/zerodeck-core/src/manager.rs:742-771`: para `previous = None` (primeira instalação),
  linha 750 remove a entrada de memória e linha 751–752 retorna; o candidato confirmado permanece
  no disco. Para substituição, a linha 754 redescobre `previous.directory`, que agora aponta para
  o candidato novo no alvo, não para a árvore antiga estacionada.
- `crates/zerodeck-core/src/installer.rs:522-525` (`commit_staged_plugin`) também propaga o erro
  de `confirm()` depois do commit.

### Saída real — falha de limpeza após journal `Confirmed`

Teste `confirmation_cleanup_failure_after_confirmed_journal_must_not_fail_confirmation` em
`crates/zerodeck-core/tests/validation_findings.rs`: commit de substituição v1→v2; torna a árvore
anterior estacionada somente leitura (`0500`) para falhar `remove_tree` depois do journal
`Confirmed`.

```text
thread 'confirmation_cleanup_failure_after_confirmed_journal_must_not_fail_confirmation' panicked at
crates/zerodeck-core/tests/validation_findings.rs:331:5:
confirmed install with pending cleanup must succeed;
confirm=Err(Io { path: ".../plugins/.demo.previous-...", source: Os { code: 13, kind: PermissionDenied, message: "Permission denied" } }),
target=Some("VERSION = 'v2'\n"), journal=Some(String("confirmed")), previous_parked=true
test result: FAILED. ...
```

### Saída real — fluxo completo do `PluginManager`

Teste `manager_install_must_not_report_cleanup_failure_after_confirmed_commit_as_failure`:
instala v2 ativo cujo `main.py` torna a árvore anterior estacionada somente leitura durante o
startup (antes do `confirm`); o worker fica pronto, `confirm()` grava `Confirmed` e falha na
limpeza.

```text
thread 'manager_install_must_not_report_cleanup_failure_after_confirmed_commit_as_failure' panicked at
crates/zerodeck-core/tests/validation_findings.rs:396:5:
confirmed install must not be reported as failure when cleanup fails;
result=Err(Io { path: ".../plugins/.demo.previous-...", source: Os { code: 13, kind: PermissionDenied, message: "Permission denied" } }),
summaries=[PluginSummary { name: "Demo", directory: "demo", version: Some("2.0.0"), load_type: EsModuleV1, disabled: false, passive: false, state: Stopped, ... }],
target=Some("from pathlib import Path\n_here = Path(__file__).resolve().parent\n..."),
journal=Some(String("confirmed"))
test result: FAILED. ...
```

Observa-se também o risco extra: no caso de substituição, `restore_after_failed_confirmation`
acaba redescobrindo o candidato v2 no diretório `demo` e o coloca no inventário como `2.0.0`
enquanto o chamador recebe erro; o journal continua `confirmed` e a árvore v1 fica estacionada.

### Variante primeira instalação (`previous=None`)

Não foi encontrada uma forma determinística, sem alterar produção, de forçar
`remove_file_if_exists(journal)` a falhar somente depois do write `Confirmed` no fluxo de primeira
instalação (as tentativas de corrida com inotify não capturaram a janela entre `rename` e
`unlink`). Ainda assim, a falha pós-`Confirmed` está comprovada no mesmo `confirm()` acima e o
ramo de primeira instalação é inequívoco por código: `manager.rs:742-753` remove a entrada de
memória e retorna quando `previous` é `None`, deixando o candidato confirmado no disco. A variante
é, portanto, consequência direta do mesmo erro propagado.

### Veredito do achado 10

**CONFIRMADO** — `confirm()` devolve erro após o commit durável de sucesso quando a limpeza falha;
o manager trata isso como falha de instalação, interrompe/reinicia worker e mexe no inventário,
embora o candidato confirmado permaneça no disco; na primeira instalação o ramo `previous=None`
remove a entrada em memória. A correção proposta (distinguir falha antes do commit de sucesso de
sucesso com limpeza pendente) é necessária.

---

## Testes criados (apenas testes e relatório neste commit)

- `hosts/python/tests/test_runner.py`
  - `SyncMainLifecycleTests.test_non_finite_result_returns_valid_json_error_with_original_id`
- `hosts/python/tests/test_ipc.py`
  - `JsonLineTransportConcurrencyTests.test_send_json_rejects_non_finite_values_without_writing`
- `crates/zerodeck-core/tests/validation_findings.rs`
  - `non_finite_python_results_must_not_time_out_the_ipc_call` (08, worker Python real)
  - `cancelled_admitted_setting_write_must_keep_disk_and_memory_consistent` (09)
  - `confirmation_cleanup_failure_after_confirmed_journal_must_not_fail_confirmation` (10)
  - `manager_install_must_not_report_cleanup_failure_after_confirmed_commit_as_failure` (10)
- `crates/zerodeck-server/tests/validation_findings.rs`
  - `ws_set_setting_timeout_must_not_cancel_an_admitted_disk_mutation` (09, WebSocket real)

Todos os testes novos falham no código atual, como esperado para regressões antes da correção:

```text
# Python completo (unittest discover -s hosts/python/tests)
Ran 30 tests in 0.952s
FAILED (failures=5)
# as 5 falhas são as 3 asserções novas (4 subcasos de evento + runner); nenhum teste antigo falhou

# Rust core
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out

# Rust server
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

## Riscos adicionais que a revisão não viu

1. **Eventos não finitos são silenciosamente perdidos, não só respostas.** `decky.emit` usa
   `JsonLineTransport.send_json` (`ipc.py:61-65`), que também emite `NaN`. O supervisor ignora a
   linha e nenhum erro chega ao plugin ou ao frontend; a correção `allow_nan=False` em
   `send_json` fará `await decky.emit(...)` levantar `ValueError` em plugins que antes “funcionavam”
   silenciosamente. Vale decidir se o erro deve falhar a chamada do plugin ou ser convertido em
   evento de erro, e cobrir isso em teste.
2. **Perda de ordenação/escrita concorrente em `persist_settings`.** Quando o future é cancelado,
   `_writer` (mutex `settings_writer`) é liberado enquanto o `spawn_blocking` antigo ainda está
   gravando. Uma escrita subsequente pode preparar a partir da memória antiga e as duas tarefas
   podem fazer `rename` fora de ordem, deixando disco e memória divergentes de forma mais grave
   que o caso de uma única escrita. A correção deve manter a posse do lock/resultado até o
   término da escrita e aplicar o resultado, não apenas “destacar” o bloqueio.
3. **Timeout de instalação/uninstall também é cancelável.** `socket.rs:260-271` só amplia o prazo
   para `install_timeout`; ele continua sendo um `timeout_at` que descarta a future de
   `dispatch_call`. Instalação/desinstalação parcialmente aplicadas podem sofrer o mesmo padrão de
   cancelamento; a frase “instalação e uninstall são administração” não elimina o cancelamento,
   apenas o adia.
4. **Cache de sincronização grava o timeout como resultado da mutação.** `WsSyncCache` completa a
   entrada em voo com `CallTimeoutError`; um `FULL_SYNC` posterior pode receber o timeout
   cacheado mesmo que a mutação tenha continuado no `spawn_blocking` (ou no worker). Para rotas
   mutantes isso agrava a ambiguidade de estado.
5. **No achado 10, o ramo de substituição não restaura o inventário antigo.** Em
   `restore_after_failed_confirmation` (`manager.rs:754-758`), `previous.directory` é o nome do
   diretório alvo (`demo`), que após o swap contém o candidato v2; a redescoberta devolve v2, não
   a árvore estacionada v1. No nosso teste o summary final ficou `Demo 2.0.0` enquanto o chamador
   recebeu `Err`. Além disso, se `had_running_worker` fosse verdadeiro, o manager reiniciaria o
   worker v2 após tê-lo desligado, apesar de reportar falha.
6. **Falha de limpeza em `commit_staged_plugin` fora do manager.** A API pública
   `commit_staged_plugin` (`installer.rs:522-525`) chama `pending.confirm()?`; qualquer consumidor
   direto (ex.: fluxos de adoção/updater) herda o mesmo “sucesso durável + `Err`” e pode tratar
   como falha.
7. **Log de linha IPC malformada sem correlação.** `supervisor.rs:1800-1802` registra apenas
   plugin e erro de parse, sem id/amostra; qualquer linha malformada (não só NaN) sequestra a
   chamada até o timeout. Ao endurecer a serialização, vale garantir que o fallback de erro nunca
   inclua valores não finitos e sempre preserve o id original.
