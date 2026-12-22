# Validação independente — achados 05, 06 e 07 (ciclo de vida de plugins)

Data: 2026-12-22
Base: `13fa000` (`feat(tui): add ratatui terminal dashboard and port release scripts to Rust (#117)`)
Ambiente: Docker Compose (`docker compose --profile dev run --rm --no-deps dev ...`), Node `v26.13.1`, pnpm `12.29.0`.
Nenhum arquivo de produção foi alterado. Foram adicionados apenas testes de regressão em `frontend/tests/` e este relatório em `notes/`.

## Resumo

| Achado | Sub-achado                                                                                          | Veredito                                  |
| ------ | --------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| 05     | Reativação de ESM reutiliza URL/módulo em cache e perde eventos; recarga explícita recupera         | **CONFIRMADO**                            |
| 06     | Remoção antes de resolver importação ESM executa a factory                                          | **CONFIRMADO**                            |
| 06     | Remoção antes de resolver download legado executa a factory                                         | **CONFIRMADO**                            |
| 06     | Conectar a API e falhar antes de publicar deixa listener (inclusive após remoção)                   | **CONFIRMADO**                            |
| 06     | Erro de importação permanece após remover o nome do inventário                                      | **CONFIRMADO**                            |
| 07     | `plugins()` mantém ordem de inserção após reordenação; `pluginSummaries()`/painel seguem o servidor | **CONFIRMADO** (ordem pública divergente) |
| 07     | Lista visual do painel invertida após reordenação                                                   | **REFUTADO** (o painel usa os resumos)    |
| 07     | Descarregar B cancela seletor aberto em A com `AbortError`                                          | **CONFIRMADO**                            |

Vereditos gerais: **05 CONFIRMADO**, **06 CONFIRMADO**, **07 PARCIAL** (ordem visual refutada; `plugins()` divergente e cancelamento global do seletor confirmados).

---

## Achado 05 — ESM volta a aparecer sem receber eventos

### Código localizado

- `frontend/src/decky/api.ts:525-537`: `installDeckyApi` instala o hook global que `@decky/api` lê na avaliação do módulo; `connect()` cria a API e guarda o disposer em `apiDisposers` (`api.ts:515`, `api.ts:530-534`).
- `frontend/src/decky/api.ts:311` e `api.ts:396-402`: `createLoaderApi` registra `onPluginEvent` no router e o `dispose` remove esse listener e limpa `listeners` (`listeners.clear()`).
- `frontend/src/decky/plugin-loader.ts:339-365`: `unload` chama `disposeDeckyApi(name)` (`:357`), desfazendo a inscrição de eventos da API capturada pelo módulo.
- `frontend/src/decky/plugin-loader.ts:408-427`: `loadEsm` monta a URL com `generationKey(summary)` (`:412-414`) e só incrementa a geração em `reload()` (`:367-374`). Desativar e reativar não passa por `reload()`, então reutiliza exatamente a mesma URL; o `import()` devolve o módulo já avaliado, cujo hook `connect()` já rodou e apontava para a API descartada.
- `frontend/src/decky/plugin-loader.ts:464-469`: `generationKey` só varia por identidade do artefato e pela geração global incrementada em `reload`.

### Teste criado

`frontend/tests/validation-finding-05.test.ts`
`reactivating an ESM plugin keeps delivering events after disable/re-enable (finding 05)`

O teste simula um bundle que captura a API via o hook global na avaliação do módulo e registra o listener de `tick` na factory, imitando `@decky/api` empacotado no plugin. Executa carregar → desativar → reativar → `reload()` e dispara um evento após cada etapa.

Comando:

```bash
docker compose --profile dev run --rm --no-deps dev \
  node --test frontend/tests/validation-finding-05.test.ts
```

Saída (falha esperada antes da correção):

```text
✖ reactivating an ESM plugin keeps delivering events after disable/re-enable (finding 05)
  AssertionError [ERR_ASSERTION]: reactivation must rebind the plugin event subscription; observed [1,1,1,2]
  + actual - expected

    [
      1,
      1,
  +   1,
      2,
  -   3
    ]

  actual: [ 1, 1, 1, 2 ],
  expected: [ 1, 1, 2, 3 ],
```

As asserções anteriores de URL passaram: `importedUrls[0] === importedUrls[1]` (reativação reutiliza a URL) e `importedUrls[0] !== importedUrls[2]` (recarga explícita usa URL nova). Portanto o módulo só volta a receber eventos após `reload()`, e não na reativação.

### Veredito

**CONFIRMADO.** A reativação publica o plugin novamente (`loader.sync([summary()])`), mas mantém a API antiga cujo listener foi removido em `unload`, produzindo a contagem `[1, 1, 1, 2]` em vez de `[1, 1, 2, 3]`.

---

## Achado 06 — Remoção durante importação e inicialização parcial

### Código localizado

- `frontend/src/decky/plugin-loader.ts:209-258`: `applyInventory` só chama `unload` para resumos presentes com `disabled` (`:229-234`) e para nomes em `loaded` que saíram de `enabled` (`:235-239`). Um nome que desapareceu enquanto ainda está pendente (em `loadTokens`/`inflight`) ou que falhou (em `errors`) não é reconciliado.
- `frontend/src/decky/plugin-loader.ts:276-337`: `loadPlugin` chama `loadEsm`/`loadLegacy` (`:290-293`) e só verifica o estado desejado depois (`:302-314`), quando a factory já foi chamada.
- `frontend/src/decky/plugin-loader.ts:408-427`: `loadEsm` verifica o token após o `import` (`:419`) e chama `factory()` (`:426`) sem verificar se o nome ainda está no inventário.
- `frontend/src/decky/plugin-loader.ts:429-462`: `loadLegacy` verifica o token após o `fetchText` (`:443`), mas avalia o bundle (`:449-452`) e chama `factory(...)` (`:461`) antes da verificação de estado desejado em `loadPlugin`.
- `frontend/src/decky/plugin-loader.ts:339-357`: `unload` incrementa o token e limpa `inflight` (`:341-349`), mas retorna cedo em `if (!existing) return;` (`:350-351`) antes de `disposeDeckyApi(name)` (`:357`). Assim uma tentativa pendente/falha que já conectou a API nunca é descartada pelo `unload`.
- `frontend/src/decky/plugin-loader.ts:326-336`: no `catch`, o erro é gravado em `this.errors`, mas `applyInventory` não remove erros de nomes que saíram do inventário.

### Testes criados

`frontend/tests/validation-finding-06.test.ts`

1. `removing an ESM plugin before its import resolves never runs its factory (finding 06)`
2. `removing a legacy plugin before its bundle download resolves never evaluates it (finding 06)`
3. `a plugin that connects the API and fails to load leaks no event listener (finding 06)`
4. `removing a plugin whose import failed clears its stale load error (finding 06)`

Comando:

```bash
docker compose --profile dev run --rm --no-deps dev \
  node --test frontend/tests/validation-finding-06.test.ts
```

Saída (falhas esperadas antes da correção):

```text
✖ removing an ESM plugin before its import resolves never runs its factory (finding 06)
  AssertionError [ERR_ASSERTION]: an uninstalled plugin must not evaluate its ESM factory; ran 1x
  actual: 1,
  expected: 0,

✖ removing a legacy plugin before its bundle download resolves never evaluates it (finding 06)
  AssertionError [ERR_ASSERTION]: an uninstalled legacy bundle must not evaluate its factory; ran 1x
  actual: 1,
  expected: 0,

✖ a plugin that connects the API and fails to load leaks no event listener (finding 06)
  AssertionError [ERR_ASSERTION]: a failed load must release its API listener, afterFailure=1, afterRemoval=1, eventsDelivered=1
  actual: 1,
  expected: 0,

✖ removing a plugin whose import failed clears its stale load error (finding 06)
  AssertionError [ERR_ASSERTION]: removing a plugin from the inventory must drop its stale import error
  + actual - expected

  + [
  +   {
  +     error: 'Error: load failed',
  +     name: 'Broken'
  +   }
  + ]
  - []

  actual: [ { name: 'Broken', error: 'Error: load failed' } ],
  expected: [],
```

Interpretação da evidência:

- ESM: o `sync([])` não invalida o token de `Late`; a factory ESM roda `1x` após a remoção.
- Legado: o mesmo vale para o bundle legado; a factory roda `1x` após a remoção.
- API: após a falha, sobra `1` listener de `loader/plugin_event`, o plugin ainda recebe `1` evento (`eventsDelivered=1`), e após `sync([])` o listener continua `1` (`afterRemoval=1`).
- Erro: `loadErrors()` continua com `{ name: 'Broken', error: 'Error: load failed' }` depois de `sync([])`.

Observação de escopo: o caminho de **desativação** (`summary.disabled = true`) já invalida o token porque `applyInventory` chama `unload(summary.name)` (`plugin-loader.ts:229-233`); o defeito confirmado ocorre quando o nome é **removido** do inventário (por exemplo, uninstall/remoção da lista) ou quando a tentativa falha antes de publicar uma definição.

### Veredito

**CONFIRMADO** para todos os sub-achados (factory ESM tardia, factory legada tardia, listener de API vazado e erro de importação persistente).

---

## Achado 07 — Ordem pública e seletor de arquivos

### Ordem após reordenação

Código:

- `frontend/src/decky/plugin-loader.ts:131-166`: `snapshot()` monta `plugins` de `this.loaded.values()` (ordem de inserção do `Map`) e `summaries` de `this.summaries.values()` (ordem do snapshot do backend). O comentário de `plugins()` em `:153` diz “in backend order”, o que não é verdade após reordenação.
- `frontend/src/qam/app.ts:348-374`: o painel usa `pluginSnapshot.summaries` para montar `QamPluginEntry[]` (`summaries.map(...)` em `:361`), associando a definição por nome via `loadedByName`.
- `frontend/src/qam/plugins/panel.ts:6-48`: a lista visual renderiza `props.plugins.map(...)`, preservando a ordem de `summaries`.
- No backend, `crates/zerodeck-core/src/manager.rs:1007-1030` e `:1337-1365` ordenam `list_plugins()` por `pluginOrder` antes de enviar os resumos.

Teste criado:

`frontend/tests/validation-finding-07.test.ts`
`reorder moves summaries and the rendered QAM list, not plugins() insertion order (finding 07)`

Carrega Alpha/Beta, aplica `sync([Beta, Alpha])`, verifica `plugins()` e `pluginSummaries()`, e monta o `QamApp` real com esse loader para inspecionar a ordem renderizada no DOM.

Saída (teste passa no código atual, documentando o comportamento):

```text
✔ reorder moves summaries and the rendered QAM list, not plugins() insertion order (finding 07)
ℹ tests 2
ℹ pass 1
ℹ fail 1
```

Asserções que passaram: `plugins()` devolve `['Alpha', 'Beta']` (ordem de inserção/carga), `pluginSummaries()` devolve `['Beta', 'Alpha']` (ordem do servidor) e a lista visual renderizada devolve `['Beta', 'Alpha']`.

Veredito da ordem:

- `plugins()` mantém a ordem de inserção após reordenação: **CONFIRMADO**.
- A lista visual estar invertida/desatualizada: **REFUTADO** — o painel usa os resumos e renderiza a ordem do servidor (`['Beta', 'Alpha']`). Permanece apenas a divergência documental/contratual de `plugins()` (comentário “in backend order” em `plugin-loader.ts:153`) para consumidores externos de `DeckyPluginLoader.plugins()`.

### Seletor de arquivos

Código:

- `frontend/src/qam/file-picker.ts:112-119`: existe um único conjunto global `activePickers` e `cancelActivePickers()` cancela todos os diálogos abertos.
- `frontend/src/qam/file-picker.ts:208-218` e `:304`: cada diálogo aberto se registra em `activePickers` sem vínculo com o plugin dono; cancelar rejeita com `AbortError` (`file-picker.ts:105-109`, `:216`).
- `frontend/src/decky/plugin-loader.ts:350-364`: qualquer `unload` de plugin publicado chama `cancelActivePickers()` em `:360`, mesmo que o diálogo pertença a outro plugin.

Teste criado:

`unloading an unrelated plugin does not abort an open file picker (finding 07)`

O teste carrega Alpha (cuja API legada abre o seletor real em JSDOM) e Beta; com o diálogo de Alpha aberto, chama `loader.unload('Beta')`.

Saída (falha esperada antes da correção):

```text
✖ unloading an unrelated plugin does not abort an open file picker (finding 07)
  AssertionError [ERR_ASSERTION]: unloading unrelated Beta must not cancel Alpha's picker (settled with AbortError: file picker cancelled)
  true !== false
  actual: true,
  expected: false,
```

Veredito do seletor: **CONFIRMADO.**

### Veredito do achado 07

**PARCIAL.** A alegação de lista visual invertida é **REFUTADA** (o painel segue os resumos do servidor); confirma-se que `plugins()` mantém ordem de inserção e que descarregar um plugin não relacionado cancela o seletor de arquivos aberto por outro plugin com `AbortError`.

---

## Testes criados e estado da suíte

Arquivos adicionados (somente testes):

- `frontend/tests/validation-finding-05.test.ts`
- `frontend/tests/validation-finding-06.test.ts`
- `frontend/tests/validation-finding-07.test.ts`

Resultado dos novos testes: **7 testes, 6 falhas esperadas (defeitos confirmados) e 1 passe (comportamento de ordem visual documentado)**.

Suíte completa do frontend (todos os arquivos de `frontend/tests/`):

```text
ℹ tests 351
ℹ pass 345
ℹ fail 6
```

As 6 falhas são exatamente os novos testes de regressão dos defeitos confirmados; os testes existentes continuam passando. Lint e typecheck do frontend passaram:

```bash
docker compose --profile dev run --rm --no-deps dev bash -lc \
  'pnpm --dir frontend exec biome check tests/validation-finding-05.test.ts tests/validation-finding-06.test.ts tests/validation-finding-07.test.ts && pnpm --dir frontend lint && pnpm --dir frontend typecheck'
```

```text
Checked 3 files in 19ms. No fixes applied.
$ biome check .
Checked 164 files in 601ms. No fixes applied.
$ tsc --noEmit -p tsconfig.json && tsc --noEmit -p tsconfig.node.json
```

---

## Riscos adicionais não cobertos pela revisão

1. **Geração global do loader e retry de CEF** (`plugin-loader.ts:115`, `:367-374`, `:464-469`): `reload()` incrementa uma geração global, então recarregar A também muda a URL de B em cargas posteriores. Mais grave: um retry de CEF cria um novo `PluginLoader` com geração `0` (`index.ts:300-308`), reutilizando a mesma URL ESM no mesmo documento; o módulo em cache continua ligado à API antiga já descartada, então o Achado 05 também pode ocorrer na primeira carga após um retry, não só após reativar.
2. **Retenção ilimitada do cache de módulos**: adotar uma URL nova por ativação (correção proposta para o 05) fará o mapa de `import()` do CEF acumular um grafo de módulos por ciclo desativar/ativar; mesmo hoje cada `reload()` já cria uma entrada permanente. A retenção precisa ser medida no CEF/Chromium antes de escolher essa estratégia.
3. **`apiDisposers` indexado só pelo nome do plugin** (`api.ts:515`, `:525-543`): conexões de tentativas diferentes do mesmo plugin compartilham a mesma chave. Um `connect()` tardio da tentativa A pode descartar a conexão da tentativa B; simetricamente, uma limpeza tardia baseada em nome pode remover o listener de B. A correção do 06 deve usar handles/tentativas por identidade própria, não `disposeDeckyApi(name)` global.
4. **Seletor de arquivos também é cancelado globalmente em outros fluxos**: `cancelActivePickers()` não distingue dono, então descarregar um plugin cancela também o seletor de instalação local do próprio QAM (`app.ts` → `openPicker`) e qualquer outro modal de arquivo aberto. Além disso, `unload` retorna antes de `cancelActivePickers()` quando o plugin ainda não foi publicado (`plugin-loader.ts:350-351`), deixando diálogos abertos por tentativas pendentes/falhas sem cancelamento; o inverso do Achado 07.
5. **Vazamento do listener de API em `dispose()`/retry** (`plugin-loader.ts:387-406`): `dispose()` invalida tokens de `loadTokens.keys()` e limpa `inflight`, mas só chama `unload` para nomes em `loaded`. Uma tentativa pendente/falha que já chamou `connect()` mantém o listener no router antigo mesmo durante o descarte do loader.
6. **Mais consequências do erro obsoleto do 06**: `errors` não é reconciliado com o inventário, e o painel renderiza `pluginSnapshot.errors` independentemente de o nome ainda existir (`qam/app.ts:442-454`), então um plugin removido pode continuar exibindo “Frontend failed” até uma nova carga/recarga.
7. **Contrato público de `plugins()`**: o comentário promete ordem do backend (`plugin-loader.ts:153`), mas a implementação usa ordem de inserção do `Map`; consumidores fora do painel (incluindo `DeckyPluginLoader.plugins()`) observam ordem antiga após reordenação. O teste do 07 deixa isso explícito.
