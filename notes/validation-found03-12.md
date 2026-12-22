# Validação independente — achados 03 (montagem dupla QAM) e 12 (modo configurado × modo em uso)

- **Data:** 2026-12-22
- **Base:** branch `ygorsimoes/zd-v-03-12`, commit `13fa000`
- **Ambiente:** tudo executado em Docker (`docker compose --profile dev run --rm --no-deps dev ...`), imagem `zerodeck-dev:local`, Node `v26.13.1`, toolchain Rust do repositório.
- **Escopo:** validação e testes de regressão apenas. Nenhum arquivo de produção foi alterado.
- **Arquivos adicionados:** `frontend/tests/finding-03-double-mount.test.ts`, `frontend/tests/finding-12-mode.test.ts`, `crates/zerodeckd/tests/qam_mode_regression.rs`, `notes/validation-found03-12.md`.

## Resumo executivo

| Achado | Veredito | Evidência principal |
|---|---|---|
| **03 (P0)** montagem dupla do QAM | **CONFIRMADO** (P0 alcançável pelo caminho de produção) | `QamHost.mount()` chama `native.mount()` em `host.ts:127` e depois `adapter.mount()` em `host.ts:137` no mesmo adaptador; 13 dos 14 testes de regressão falham |
| **12 (P1)** modo configurado × modo em uso | **CONFIRMADO** (P1, inclusive em `auto → off → auto` no mesmo documento) | daemon lê o modo só ao criar o supervisor (`zerodeckd/src/main.rs:475`); supervisor congela `qam_mode`; `bootstrap-page.js` reutiliza página ativa sem sinalizar mudança de modo; teste com binário real `zerodeckd` falha |

---

# Achado 03 — montagem dupla do QAM (P0)

## Código relevante

- `frontend/src/qam/host.ts:105-150`: quando há renderer nativo, cria o adaptador (`113-125`), chama `native.mount()` (`127`), guarda `adapter = native` (`128`) e depois chama `adapter.mount()` novamente (`137`). O mesmo adaptador recebe `mount()` duas vezes.
- `frontend/src/qam/native/adapter.ts:94-137`: `mount()` não é idempotente; cada chamada executa `patch = installPatch(...)`, sobrescrevendo o handle anterior.
- `frontend/src/qam/native/adapter.ts:141-146`: `unmount()` restaura apenas o último handle; a primeira instalação permanece.
- `frontend/src/qam/native/tab.ts:33-40`: `appendTab()` deduplica somente por `id` (`zerodeck-qam`), engolindo a segunda injeção e escondendo o wrapper vazado.
- `frontend/src/steam/patch.ts:41-65`: o wrapper produzido por `wrap(original)` não consulta `active`; `restore()` só desfaz a propriedade e não torna referências retidas inertes.
- `frontend/tests/steam-patch.test.ts:23-33`: o teste chamado “a disposed wrapper stays inert” nunca invoca `handle.wrapper` depois de `restore()`, por isso não detecta o problema.
- `frontend/src/qam/host.ts:233-260` (`showOverlay`) e `263-282` (`unmount`): após falha tardia/desmontagem, o wrapper vazado da primeira instalação continua instalado.
- Caminho de produção: `frontend/src/index.ts:321-349` descobre o renderer e injeta `nativeRenderer` em `new QamHost(...)`; `index.ts:331` passa `nativeMode` derivado de `window.__zerodeckQamMode`. Os testes usam `QamHost` + `createNativeQamAdapter` reais, com apenas renderer/DOM falsos.

## Testes de regressão criados

`frontend/tests/finding-03-double-mount.test.ts` (14 testes; 13 falham antes da correção, 1 já passa):

1. `host unmount restores the original native renderer reference`
2. `after host unmount the Steam renderer returns only its original tabs`
3. `host native mount installs one wrapper and unmount removes it`
4. `adapter mount is idempotent`
5. `a retained wrapper is inert even after a single adapter unmount`
6. `a retained wrapper does not report failures after unmount`
7. `no callbacks from a retired adapter generation are emitted`
8. `100 mount/render/unmount cycles restore the original renderer and leave no tab`
9. `remounting the host creates a new native tab identity`
10. `remounting is not stuck prepared behind a stale deduplicated tab`
11. `a late structural failure falls back to the overlay once` (**já passa**)
12. `after a late fallback the native renderer no longer injects a tab`
13. `a third-party wrapper survives unmount and the old ZeroDeck wrapper is inert`
14. `installPatch returns a wrapper that is inert after restore`

Comando (Docker):

```bash
docker compose --profile dev run --rm --no-deps dev node --test \
  frontend/tests/finding-03-double-mount.test.ts
```

Saídas relevantes (antes de qualquer correção):

```text
✖ finding 03: host unmount restores the original native renderer reference
  AssertionError [ERR_ASSERTION]: unmount must restore the original renderer instead of the first of two stacked wrappers
  + [Function (anonymous)]
  - [Function: original]

✖ finding 03: after host unmount the Steam renderer returns only its original tabs
  actual: [ 'steam', 'zerodeck-qam' ]
  expected: [ 'steam' ]

✖ finding 03: host native mount installs one wrapper and unmount removes it
  AssertionError: host must not call mount twice on the same native adapter
  2 !== 1
  actual: [ 'prepared', 'prepared' ]
  expected: [ 'prepared' ]

✖ finding 03: adapter mount is idempotent
  actual: [ 'prepared', 'prepared' ]
  expected: [ 'prepared' ]

✖ finding 03: a retained wrapper is inert even after a single adapter unmount
  actual: [ 'steam', 'zerodeck-qam' ]
  expected: [ 'steam' ]

✖ finding 03: a retained wrapper does not report failures after unmount
  actual: [ 'shape_unknown' ]
  expected: []

✖ finding 03: no callbacks from a retired adapter generation are emitted
  actual: [ 'ready' ]
  expected: []

✖ finding 03: 100 mount/render/unmount cycles restore the original renderer and leave no tab
  AssertionError: cycle 0: renderer must be restored after unmount
  + [Function (anonymous)]
  - [Function: original]

✖ finding 03: remounting the host creates a new native tab identity
  AssertionError: remount must append a new tab, not reuse the leaked previous wrapper tab object

✖ finding 03: remounting is not stuck prepared behind a stale deduplicated tab
  actual: false (registered)
  expected: true

✔ finding 03: a late structural failure falls back to the overlay once

✖ finding 03: after a late fallback the native renderer no longer injects a tab
  actual: [ 'steam', 'zerodeck-qam' ]
  expected: [ 'steam' ]

✖ finding 03: a third-party wrapper survives unmount and the old ZeroDeck wrapper is inert
  actual: [ 'steam', 'zerodeck-qam' ]
  expected: [ 'steam' ]

✖ finding 03: installPatch returns a wrapper that is inert after restore
  actual: { wrapped: 'input' }
  expected: 'input'

ℹ tests 14
ℹ pass 1
ℹ fail 13
```

## Veredito por sub-achado

| Sub-achado | Veredito | Evidência |
|---|---|---|
| Host chama `native.mount` e depois `adapter.mount` na mesma instância | **CONFIRMADO** | `host.ts:127` e `host.ts:137`; saída `['prepared', 'prepared']` / `2 !== 1` |
| Cada chamada instala patch e sobrescreve o handle anterior; desmontagem restaura o primeiro wrapper | **CONFIRMADO** | `adapter.ts:104` e `141-143`; após `unmount()`, `target.quickAccessMenuBrowserView` ainda é o primeiro wrapper e o renderer devolve `['steam', 'zerodeck-qam']` |
| Deduplicação por ID disfarça a falha visual | **CONFIRMADO** | `tab.ts:37` impede segundo append; na remontagem a aba reutilizada é o objeto antigo (`notStrictEqual` falha) e o novo adaptador fica `registered=false`/`prepared` |
| Mesmo com instalação única, referência retida após desmontagem ainda injeta a aba | **CONFIRMADO** | `patch.ts:49` cria wrapper sem guarda de geração ativa; teste de montagem única devolve `['steam', 'zerodeck-qam']`, dispara `onFailure` (`shape_unknown`) e `onTransition` (`ready`) depois de `unmount()` |
| Patch de terceiro é preservado na propriedade | **PARCIAL / preservação OK, delegação falha** | `target[key] === thirdParty` foi preservado, mas chamar o terceiro após unmount ainda passa pelo wrapper ZeroDeck ativo e injeta a aba |
| Erro tardio dispara fallback uma vez | **REFUTADO como defeito** (já passa) | Teste `late structural failure falls back to the overlay once`: `surface='overlay'` e `containers.length=1` após duas falhas; porém o patch nativo não é descartado por completo (teste seguinte falha) |
| Nenhum callback da geração anterior | **CONFIRMADO (adaptador)** | Wrapper retido após unmount emite `ready` e re-registra `adapter.registered=true`; os callbacks do host têm guarda de `surfaceId`, mas o adaptador não |
| 100 ciclos / identidade nova / listener único / sem aba após desmontagem | **CONFIRMADO** | Ciclo 0 já falha na identidade do original; o listener do host é removido (testes existentes de `qam-host` passam), mas os wraps vazados acumulam e a remontagem reutiliza a aba antiga |

### Riscos adicionais vistos nesta validação

1. **Cadeia de wrappers cresce a cada ciclo:** cada `mount()` instala dois patches; `unmount()` remove só o último. Em 100 ciclos ficam ~200 wrappers/closures retidos, cada render percorre a cadeia inteira. É vazamento de memória e custo O(ciclos) por render.
2. **Aba remontada pode ficar com conteúdo/handlers da geração antiga:** além da identidade antiga, o `tab.content` reutilizado referencia o painel do adaptador anterior; o `onReady` antigo é ignorado pelo `surfaceId` atual, então o novo adaptador nunca sai de `prepared` (`registered=false`). O usuário pode ver o painel sem status íntegro ou com callbacks ligados à geração morta.
3. **Fallback tardio deixa os dois mecanismos ativos:** depois de `fail()` + `showOverlay()`, o primeiro wrapper continua instalado e injeta a aba nativa mesmo com a superfície efetiva em overlay; chamadas posteriores ao renderer continuam executando `fail` internamente (mesmo que o host ignore pelo `surfaceId`).
4. **`installPatch` não cumpre o contrato de wrapper inerte** do ADR 0021 (`docs/architecture/adr/0021-native-qam-adapter.md`): `restore()` só compara `owner[key] !== wrapper`; qualquer referência capturada antes deixa o corpo do wrap executar. Corrigir apenas `QamHost.mount()` elimina a montagem dupla, mas não elimina o caso “instalação única + referência retida”, nem wrappers de terceiros encadeados sobre o wrapper antigo.

---

# Achado 12 — modo configurado × modo em uso (P1)

## Código relevante

- `crates/zerodeck-updater/src/main.rs:4061-4103`: `run_qam` lê/escreve `state/qam-mode.json` via `QamModeStore::for_root`; `off|auto|on` só grava o arquivo. Não há sinal ao daemon em execução.
- `crates/zerodeck-updater/src/qam_mode.rs:56-96`: store do arquivo root-owned (escrita atômica, `0600`).
- `crates/zerodeckd/src/main.rs:358-380` e `468-477`: `qam_mode()` lê `ZERODECK_QAM_NATIVE` ou `<root>/state/qam-mode.json`; é chamada uma única vez na criação de `CefSupervisorConfig`.
- `crates/zerodeck-cef/src/supervisor.rs:20-38,199-222`: `qam_mode` é copiado para o supervisor na construção e congelado; não há método de atualização/releitura. O script injetado escreve `window.__zerodeckQamMode = {qam_mode};` com o valor congelado.
- `crates/zerodeck-cef/src/bootstrap-page.js:5-28`: com `state.status === 'active'` e mesmo contexto, retorna cedo, apenas atualiza instância/contexto/attempt e dispara `zerodeck:cef-attempt`; não compara nem registra o modo, não dispara `zerodeck:bootstrap-retry` e não carrega nova página.
- `frontend/src/index.ts:323-349` e `frontend/src/qam/host.ts:33-38,96-107`: `nativeMode` é lido uma vez em `window.__zerodeckQamMode !== 'off'` na construção do `QamHost`; o host guarda a opção e não tem caminho de atualização de modo. O handler de `zerodeck:cef-attempt` (`index.ts:231-242`) só adota o attempt, não reavalia o modo.
- `frontend/src/qam/native/guard.ts:12-34`: `recordFailure` só define `blockedBuild` quando `build !== undefined`; sem build, `canAttempt(undefined)` é sempre `true`.
- `frontend/src/qam/native/adapter.ts:52-56,74-79,99-101`: guard é criado por adaptador; `options.steamBuild` nunca é fornecido pelo host.
- `frontend/src/qam/host.ts:113-125`: `createNativeQamAdapter` não recebe `steamBuild` nem `guard`; `host.mount()` recria o adaptador e o guard a cada montagem.
- `crates/zerodeck-protocol/src/admin.rs:245-277` e `crates/zerodeck-protocol/src/qam.rs:44-63`: o status expõe apenas o ciclo de vida (`surface`, `phase`, `registered`, `mounted`, `visible`, `reason`); não há campos para preferência salva, modo ativo/configurado ou superfície efetiva separada. `frontend/src/qam/system/panel.ts`/`view.ts` também não exibem esses três valores.

## Testes de regressão criados

### 1) Daemon real + CDP falso (`crates/zerodeckd/tests/qam_mode_regression.rs`)

Sobe o binário real `zerodeckd` com `ZERODECK_UPDATE_ROOT` temporário, arquivo inicial `"auto"`, e um CDP falso em `127.0.0.1:8080` (`/json` + WebSocket que captura `Runtime.evaluate`). Entre injeções, muda o arquivo root para `"off"` (mesmo efeito de `zerodeck qam off`) e força novo contexto (`ctx-2`) para uma nova injeção; depois volta a `"auto"` e força `ctx-3`.

```bash
docker compose --profile dev run --rm --no-deps dev cargo test --locked \
  -p zerodeckd --test qam_mode_regression
```

Saída (falha antes da correção):

```text
running 1 test
---- live_qam_mode_change_is_not_applied_to_the_running_supervisor stdout ----
thread 'live_qam_mode_change_is_not_applied_to_the_running_supervisor' panicked at crates/zerodeckd/tests/qam_mode_regression.rs:220:5:
running supervisor injected stale mode after qam off: (() => {
  window.__zerodeckFrontendBase = "http://127.0.0.1:42923/frontend/";
  window.__zerodeckQamMode = "auto";
  window.__zerodeckCef = {"attempt":"...","context":"ctx-2","instance":"..."};
...
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.26s
```

O arquivo já era `"off"` e o supervisor injetou `window.__zerodeckQamMode = "auto";` para o novo contexto `ctx-2`. Mesmo depois de `auto → off → auto`, o supervisor jamais relê o estado; a correção precisa invalidar/reler o modo inclusive para novas injeções.

### 2) Frontend de produção em `auto → off → auto` no mesmo documento (`frontend/tests/finding-12-mode.test.ts`)

Carrega o `index.ts` real com registry webpack/QAM falso, DOM/Window/WebSocket/fetch mínimos, monta o `QamHost` nativo, aciona `onReady` para estado `active`, depois muda `window.__zerodeckQamMode` para `off` e chama o `bootstrap-page.js` real com o mesmo contexto (`ctx-1`, novo attempt, equivalente à re-injeção de página ativa).

```bash
docker compose --profile dev run --rm --no-deps dev node --test \
  frontend/tests/finding-12-mode.test.ts
```

Saída relevante:

```text
✖ finding 12: production auto -> off -> auto in the same document leaves the native surface active during off
  AssertionError [ERR_ASSERTION]: while configured mode is off, the native renderer must not still inject the ZeroDeck tab
  actual: [ 'steam', 'zerodeck-qam' ]
  expected: [ 'steam' ]

✖ finding 12: the host binds its guard to the supplied build identity across remounts
  AssertionError [ERR_ASSERTION]: after max failures the same Steam build must skip native and use the overlay directly
  actual: [ 'native', 'native', 'native' ]
  expected: [ 'native', 'native', 'overlay' ]

ℹ tests 3
ℹ pass 1
ℹ fail 2
```

Observações:

- O teste de `auto → off → auto` falha já na fase `off`: a superfície nativa continua ativa e injetando a aba. No retorno para `auto`, o estado final volta a coincidir visualmente com o inicial, **mascarando** a divergência intermediária; é necessário observar a janela em `off` (ou o status efetivo) para detectar. O teste continua validando o retorno a `auto` após uma transição `off` real.
- O terceiro teste (`the guard requires a build identifier to bound failures`) passa e documenta o contrato: sem build, o guard não bloqueia; com build explícito, bloqueia. O teste seguinte mostra que o host não encaminha esse identificador e recria adaptador/guard a cada `mount()`.
- O `bootstrap-page.js` reutiliza a página ativa por contexto mesmo que o modo tenha mudado; além disso, a checagem de reuso não inclui a instância do daemon. Assim, mesmo reiniciar apenas o daemon mantendo a página Steam aberta pode reutilizar o bundle antigo e manter o modo antigo.

### 3) CLI real `zerodeckctl qam` (Docker, root temporário)

```bash
docker compose --profile dev run --rm --no-deps dev bash -c '
  cargo build --locked -p zerodeck-updater --bin zerodeckctl --bin zerodeck >/tmp/zd-build.log 2>&1
  root=$(mktemp -d)
  ./target/debug/zerodeckctl --root "$root" qam auto
  ./target/debug/zerodeckctl --root "$root" qam status
  ./target/debug/zerodeckctl --root "$root" qam off
  ./target/debug/zerodeckctl --root "$root" qam status
  ./target/debug/zerodeckctl --root "$root" qam status --json
  printf "state-file="; cat "$root/state/qam-mode.json"; printf "\n"
  stat -c "mode=%a" "$root/state/qam-mode.json"
  rm -rf "$root"'
```

Saída:

```text
qam mode set to auto
qam mode: auto (state)
qam mode set to off
qam mode: off (state)
{
  "mode": "off",
  "source": "state"
}
state-file="off"
mode=600
```

Confirma o caminho do updater: `qam off` só persiste `"off"` em `state/qam-mode.json`; não existe notificação ao daemon/supervisor nem ao documento CEF já ativo.

## Veredito por sub-achado

| Sub-achado | Veredito | Evidência |
|---|---|---|
| Modo configurado é lido apenas na criação do supervisor; mudança via `zerodeck qam off/auto/on` não chega ao daemon em execução | **CONFIRMADO** | `zerodeckd/src/main.rs:358-380,475`; `supervisor.rs:28,38,66,203-204`; teste do binário real injeta `"auto"` para `ctx-2` após arquivo `"off"` |
| `zerodeck qam status` pode reportar modo diferente do modo em uso | **CONFIRMADO** | `main.rs:4061-4070` lê o arquivo/env, enquanto o supervisor mantém cópia congelada; saída CLI mostra `off (state)` sem efeito no supervisor |
| `bootstrap-page.js` reutiliza página ativa do mesmo contexto sem coordenar troca de modo | **CONFIRMADO** | `bootstrap-page.js:13-20` retorna após `zerodeck:cef-attempt`; teste de produção mostra superfície nativa ativa com modo configurado `off` |
| QamHost recebe `nativeMode` na construção e não acompanha mudança no mesmo documento | **CONFIRMADO** | `index.ts:323-349`, `host.ts:105-107`; teste Node com `index.ts` real falha em `off` |
| Guard depende da identidade da build, mas o host não a fornece e recria o adaptador | **CONFIRMADO** | `adapter.ts:52-56,75,99`; `host.ts:113-125`; `guard.ts:16-24`; teste do host falha com `['native','native','native']`; sem argumento, `canAttempt(undefined)` permanece `true` |
| Exibir preferência salva, modo ativo e superfície efetiva | **NÃO IMPLEMENTADO** (gap de contrato/UI) | `SystemStatus`/`QamStatus` não têm campos para preferência/modo ativo; `qam/system/panel.ts`/`view.ts` não exibem esses valores |
| `auto → off → auto` observável no mesmo documento | **CONFIRMADO** | Falha na fase `off`; o retorno visual para `auto` mascara a divergência intermediária; `bootstrap-page` também não invalida por instância do daemon |

### Riscos adicionais vistos nesta validação

1. **Reinício apenas do daemon pode não aplicar o modo:** `bootstrap-page.js` decide reuso ativo apenas por `state.status === 'active'` e `sameContext`, sem comparar modo nem `instance` do daemon. Se a página Steam continuar aberta, um novo `zerodeckd` (nova instância, novo modo) pode cair no ramo de reuso e manter o bundle/host antigo; só `bootstrap-retry`/reload real trocaria o modo.
2. **QAM `off` não desmonta a superfície nativa existente:** além de o supervisor não reler o arquivo, não há evento/rota de coordenação para desmontagem verificada do host atual; qualquer correção precisa cobrir tanto novos binds quanto a página já ativa.
3. **Guard é efetivamente inerte no caminho de produção:** mesmo quando falha estrutural acontece, `steamBuild` é `undefined`, `recordFailure` nunca fixa `blockedBuild`, e cada `mount()` do host cria novo `QamGuard`; o limite (`maxFailures=2`) nunca é atingido entre remontagens. O `fail('guard_open')` de `adapter.ts:99-101` não é alcançável pelo host atual.
4. **Ausência de observabilidade do modo:** `zerodeck qam status` (arquivo/env) e status do painel (`QamStatus` de superfície) são fontes independentes; sem exibir preferência salva, modo ativo e superfície efetiva, o operador não vê a divergência durante a janela em que o modo configurado difere do efetivo.
5. **`qam_mode()` também congela override de ambiente:** `ZERODECK_QAM_NATIVE` tem prioridade no boot (`zerodeckd/src/main.rs:360-364`) e também só é lido na criação do supervisor.

---

## Verificações executadas (Docker)

- **Testes de regressão frontend (novos):**
  `docker compose --profile dev run --rm --no-deps dev node --test frontend/tests/finding-03-double-mount.test.ts frontend/tests/finding-12-mode.test.ts`
  → `tests 17, pass 2, fail 15` (as 15 falhas são as regressões esperadas antes da correção; os 2 passes são `late structural failure falls back to the overlay once` e o contrato do guard com build explícito).
- **Teste de regressão Rust (novo):**
  `docker compose --profile dev run --rm --no-deps dev cargo test --locked -p zerodeckd --test qam_mode_regression`
  → `1 failed` (stale `auto` após arquivo `off`, como colado acima).
- **Regressão existente frontend (sem os dois arquivos de achados):**
  todos os `frontend/tests/*.test.ts` exceto `finding-*` → `tests 344, pass 344, fail 0`.
- **Regressão existente Rust relevante:**
  `cargo test --locked -p zerodeck-cef` → `44 passed, 0 failed`;
  `cargo test --locked -p zerodeckd --test daemon` → `20 passed, 0 failed, 4 ignored` (testes privilegiados).
- **Formatação/lint/typecheck:**
  - `cargo fmt --all -- --check` → passou.
  - `cargo clippy --locked -p zerodeckd --tests -- -D warnings` → passou.
  - `pnpm --dir frontend exec biome check tests/finding-03-double-mount.test.ts tests/finding-12-mode.test.ts` → passou.
  - `pnpm --dir frontend exec tsc --noEmit -p tsconfig.node.json` → passou.

**Nota sobre `just check`:** não fica verde neste commit por desenho — os testes de regressão recém-adicionados devem falhar antes da correção de produção, e o escopo desta tarefa proíbe alterar código de produção. Não foram feitas alterações em `frontend/src`, `crates/*/src` ou `justfile`. Para o teste Rust, o porta `127.0.0.1:8080` é o endpoint CDP default fixo em `CefConfig::default()`; o teste sobe um CDP falso nessa porta e assume ambiente isolado (como o container dev/CI).
