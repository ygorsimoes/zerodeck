# Validação independente — achado 02 (modo seguro ainda inicializa interface de plugins)

Data: 2026-12-22
Escopo: contrato daemon ↔ inventário WebSocket ↔ `PluginLoader` no Node e rotas HTTP de bundle.
CEF não foi iniciado; nenhuma renderização em Deck foi avaliada, exatamente como delimitado no achado.

## Veredito geral

**CONFIRMADO (P0).** Em `--safe-mode` o daemon não inicia backends, mas o inventário servido por
`loader/get_plugins` e `loader/plugins_changed` mantém `disabled=false` e `state=Stopped`; o
`PluginLoader` real trata esses plugins como habilitados e executa o carregamento de frontends.
As rotas `/plugins/...` também entregam os bundles executáveis com HTTP 200. O ADR 0003 é violado:
“discover plugins but not start backends or load frontends” (`docs/architecture/adr/0003-safe-mode.md:10-11`).

Único ajuste factual ao texto do achado: `safe_mode=true` aparece em `GET /readyz`, não em
`GET /healthz`. `GET /healthz` retorna apenas `{"status":"ok"}` (`crates/zerodeck-server/src/routes/mod.rs:143-146`);
`/readyz` retorna `safe_mode` (`crates/zerodeck-server/src/routes/mod.rs:148-157`).

## Sub-achados

| Sub-achado | Veredito | Evidência |
|---|---|---|
| `--safe-mode` marcado no daemon; `/healthz` retorna `safe_mode=true` | **PARCIAL** | O flag chega ao daemon e a `/readyz` retorna `safe_mode=true` (teste `safe_mode_refuses_executable_frontend_bundles` e teste existente `safe_mode_lists_plugins_without_running_them`). O nome da rota no achado está errado: `/healthz` é só `{"status":"ok"}` (`routes/mod.rs:143-146`); `/readyz` carrega `safe_mode` (`routes/mod.rs:148-157`). |
| Inventário mostra plugin com `state=Stopped` e `disabled=false` | **CONFIRMADO** | `PluginManager::list_plugins` usa apenas `disabled_set()` vindo de `loader.json`, sem considerar `self.safe_mode` (`crates/zerodeck-core/src/manager.rs:1007-1033`). O DTO copia `disabled` direto (`crates/zerodeck-server/src/ws/dispatch.rs:101-112`). Saída real abaixo mostra `"disabled":false,...,"state":"Stopped","passive":false`. |
| Bundle retorna HTTP 200 em safe-mode | **CONFIRMADO** | `handle_plugin_frontend_bundle`, `handle_plugin_dist_file`, `handle_plugin_assets_file` e `handle_plugin_relative_file` só consultam o path jail, sem checar `safe_mode` ou permissão efetiva (`crates/zerodeck-server/src/routes/static_files.rs:57-91,114-168,198-230`). Todas as 6 rotas testadas (ESM + legado; `frontend_bundle`, `load_main`, `dist/index.js`) retornaram `200 OK`. |
| Aplicar o inventário ao `PluginLoader` real chama a inicialização | **CONFIRMADO** | `applyInventory` filtra apenas por `summary.disabled` (`frontend/src/decky/plugin-loader.ts:209-258`). O teste em Node usa o `PluginLoader` e `parsePluginSummaries` reais contra o JSON exato do daemon: carregou os dois plugins e executou o factory ESM e o eval legado. |
| Eventos usam a mesma permissão que o inventário | **CONFIRMADO (também vulnerável)** | `emit_plugins_changed` envia `self.list_plugins()` (`manager.rs:1085-1089`) e o WebSocket serializa o mesmo DTO (`ws/socket.rs:57-61`, `ws/dispatch.rs:131-134`). Evento real `loader/plugins_changed` (disparado por `loader/set_plugin_order`) continha `disabled:false,state:"Stopped"` e inicializou os dois frontends no `PluginLoader`. |
| Recarga e reconexão | **CONFIRMADO** | `frontend/src/index.ts:382-401` relê `loader/get_plugins` e aplica `loader/plugins_changed`; `index.ts:408-415` chama `loader.reload(plugin)` em `zerodeck/plugin_reloaded`/`frontend_reloaded`. `PluginLoader::reload` chama `loadPlugin` olhando só `disabled` (`plugin-loader.ts:368-373`). No teste: reconexão recarregou o inventário e inicializou; `reload("CI Echo UI")` fez `imports` ir de 1 para 2 e executou o factory novamente. |
| Recuperação: desmontar instâncias antigas | **CONFIRMADO (risco adicional grave)** | `applyInventory` só desmonta plugins em `disabled` ou ausentes de `summaries`; um plugin já carregado com mesma versão/load_type/revision é mantido (`plugin-loader.ts:226-254`). Teste real: plugin passivo carregado em modo normal (`state=Stopped` legítimo), daemon reiniciado em `--safe-mode`; aplicar o inventário seguro manteve `loaded:["CI Echo UI"]` e `dismounts:0`. Um `reload` em seguida voltou a importar (`imports:2`, `factories:2`). |
| Sair do safe-mode recupera a escolha original | **CONFERIDO — sem regressão atual** | Teste `safe_mode_preserves_persisted_disabled_preference_across_restart` **passou** antes de qualquer correção: `loader.json` continuou `{"disabledPlugins":["DisabledUI"]}` após safe-mode; ao reiniciar sem flag, `EnabledUI` executou o backend (marcador criado), `DisabledUI` permaneceu `disabled=true,state=Stopped` sem marcador. A correção proposta deve preservar esse comportamento (permissão efetiva separada da preferência persistida). |

## Evidência de execução real (Docker)

Comandos (todos dentro de `docker compose --profile dev run --rm --no-deps dev ...`):

```text
cargo fmt --all -- --check
cargo clippy -p zerodeckd --test daemon --locked -- -D warnings
cargo test -p zerodeckd --test daemon safe_mode_ --locked -- --nocapture
```

`fmt` e `clippy` passaram. O teste filtrado tem 5 testes: 2 passam (o existente e o de preservação da
preferência) e os 3 novos de regressão falham conforme esperado antes da correção (exit 101).

Trechos reais da saída:

```text
running 5 tests
test safe_mode_lists_plugins_without_running_them ... ok
test safe_mode_preserves_persisted_disabled_preference_across_restart ... ok

thread 'safe_mode_inventory_events_reconnect_and_reload_never_initialize_frontends' panicked:
safe mode must not initialize frontend code from inventory, events, reconnect or reload; failures: [
    "initial inventory: {\"dismounts\":0,\"errors\":[],\"factories\":1,\"imports\":1,\"legacyDismounts\":0,\"legacyFetches\":1,\"loaded\":[\"CI Legacy UI\",\"CI Echo UI\"],\"summaries\":[{\"disabled\":false,\"failure_reason\":null,\"load_type\":1,\"name\":\"CI Echo UI\",\"passive\":false,\"revision\":null,\"state\":\"Stopped\",\"version\":\"1.0.0\"},{\"disabled\":false,\"failure_reason\":null,\"load_type\":0,\"name\":\"CI Legacy UI\",\"passive\":true,\"revision\":null,\"state\":\"Stopped\",\"version\":null}]}",
    "reconnect inventory: {\"dismounts\":0,\"errors\":[],\"factories\":1,\"imports\":1,\"legacyDismounts\":0,\"legacyFetches\":1,\"loaded\":[\"CI Legacy UI\",\"CI Echo UI\"],...}",
    "plugins_changed event: {\"dismounts\":0,\"errors\":[],\"factories\":1,\"imports\":1,...,\"loaded\":[\"CI Legacy UI\",\"CI Echo UI\"],...}",
    "reload event: {\"dismounts\":1,\"errors\":[],\"factories\":2,\"imports\":2,...,\"loaded\":[\"CI Legacy UI\",\"CI Echo UI\"],...}",
]

thread 'safe_mode_refuses_executable_frontend_bundles' panicked:
safe mode must not serve executable plugin frontends, but served: [
    "/plugins/CI%20Echo%20UI/frontend_bundle -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
    "/plugins/load_main/CI%20Echo%20UI -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
    "/plugins/CI%20Echo%20UI/dist/index.js -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
    "/plugins/CI%20Legacy%20UI/frontend_bundle -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
    "/plugins/load_main/CI%20Legacy%20UI -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
    "/plugins/CI%20Legacy%20UI/dist/index.js -> 200 OK (\"export default () => ({ content: 'panel' });\\n\")",
]

thread 'safe_mode_recovery_unloads_frontends_loaded_before_restart' panicked:
entering safe mode must unload already-loaded frontends and reject reloads; failures: [
    "apply safe inventory: {\"dismounts\":0,\"errors\":[],\"factories\":1,\"imports\":1,...,\"loaded\":[\"CI Echo UI\"],\"summaries\":[{\"disabled\":false,...,\"passive\":true,...,\"state\":\"Stopped\"}]}",
    "reload while in safe mode: {\"dismounts\":1,\"errors\":[],\"factories\":2,\"imports\":2,...,\"loaded\":[\"CI Echo UI\"],...}",
]

test result: FAILED. 2 passed; 3 failed; 0 ignored; 0 measured; 23 filtered out
```

## Testes criados

Todos em `crates/zerodeckd/tests/daemon.rs` (somente testes; nenhum código de produção alterado):

- `safe_mode_refuses_executable_frontend_bundles` (linha 1817) — falha antes da correção; cobre ESM e
  legado nas rotas `frontend_bundle`, `load_main` e `dist/index.js`.
- `safe_mode_inventory_events_reconnect_and_reload_never_initialize_frontends` (linha 1876) — falha
  antes da correção; exercita o `PluginLoader` e `parsePluginSummaries` reais no Node contra o
  inventário e o evento `loader/plugins_changed` reais do daemon, além de reconexão e reload;
  verifica que o backend não executa e que o inventário de diagnóstico continua listando os plugins.
- `safe_mode_recovery_unloads_frontends_loaded_before_restart` (linha 2012) — falha antes da
  correção; plugin passivo (`state=Stopped` em modo normal) é carregado legitimamente, depois o
  daemon reinicia em safe-mode e o inventário deve desmontá-lo e bloquear reload.
- `safe_mode_preserves_persisted_disabled_preference_across_restart` (linha 2072) — passa hoje e
  serve de guarda de regressão para “sair do safe-mode recupera a escolha original”.

Helpers novos: `LOADER_PROBE` (linha 1640), `write_frontend_plugin` (1710),
`run_loader_probe` (1750), `get_plugin_list`, `loader_probe_after_daemon_start`.

Observação sobre `just check`: não foi usado como critério de verde porque os três testes de
regressão foram deliberadamente escritos para falhar no código atual; `fmt` e `clippy -D warnings`
do alvo de teste passaram.

## Riscos adicionais que a revisão não viu

1. **Watcher de debug continua ativo em safe-mode e emite recarga de frontend.** O daemon inicia o
   watcher mesmo em safe-mode (`crates/zerodeckd/src/main.rs:736-742`), `debug_plugins_snapshot`
   filtra apenas `disabled` e não `safe_mode` (`manager.rs:1066-1076`), e `flush_due` emite
   `FrontendReloaded` sem checar safe-mode (`watcher.rs:249-283`). O frontend reage chamando
   `loader.reload(plugin)` (`frontend/src/index.ts:412-415`). Se a correção bloquear somente o
   inventário inicial, essa recarga ainda pode ser um caminho de execução; ela precisa ser gated
   pela mesma permissão efetiva (e o teste `safe_mode_recovery_unloads_frontends_loaded_before_restart`
   cobre o lado do loader).
2. **Eventos `zerodeck/plugin_reloaded` e `zerodeck/frontend_reloaded` não carregam inventário nem
   permissão.** O handler do frontend chama `loader.reload()` diretamente; portanto a permissão
   efetiva precisa estar no estado/resumo guardado pelo loader e ser verificada em `reload`, não só
   em `applyInventory`.
3. **Rotas de bundle não checam nem `disabled`.** Fora do safe-mode, `/plugins/<nome>/frontend_bundle`
   e `/dist/index.js` também são servidos para plugin desabilitado em `loader.json`; a rota só abre
   o arquivo no jail. Em safe-mode isso vale para todos os plugins. A correção deve decidir se a
   entrega é negada para qualquer plugin sem permissão efetiva de carregamento.
4. **Plugin passivo tem `state=Stopped` em uso normal.** O teste de recuperação usa um plugin passivo
   carregado legitimamente no modo normal: qualquer correção que filtre `state == Stopped` quebraria
   frontends legítimos. É necessário um sinal de permissão efetiva distinto da preferência
   persistida.
5. **Cobertura anterior insuficiente.** O teste existente
   `safe_mode_lists_plugins_without_running_them` (`daemon.rs:1557-1632`) só verificava marcador de
   backend e `SafeModeError` em `enable_plugin`; não verificava `disabled`, carregamento de frontend
   nem entrega de bundles.
