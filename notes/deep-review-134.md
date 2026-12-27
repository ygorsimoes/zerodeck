# Deep review do PR #134 e da marca mesclada (#133)

Branch revisada: `review-pr134` (`origin/ygorsimoes/ux-implement`, head `b967bab8b16c3d29f3082291136ea8d4378c98cb`) contra `origin/main` (`0720a1a17ce0cf5d6de0d2f38f5c627297bbc870`, merge do PR #133). Revisão independente e read-only sobre código, `website/dist`, cálculos WCAG 2.1 e execução real de testes no container Docker do projeto.

## Veredito

**Mergeável após correções P0.**
A maior parte do audit (`notes/ux-audit.md`) e da marca Emblema (#133) foi implementada com boa qualidade e ganhos reais de performance (`237.0 KB → 16.8 KB` JS externo em `/download/`, `653.3 KB → 525.8 KB` JS eager nos docs, 38/38 testes Playwright e 25/25 unitários verdes), mas há 4 achados P0 objetivos (19 ADRs com `meta description` duplicada, foco escapando do `SearchDialog`, bordas de botões secundários/código abaixo de 3:1 + token dark no limite sobre `accent`, e asserção vazia no teste de overflow/scrollables).

## Achados por severidade

### P0 — quebra objetivo (AA, teste mentindo, regressão, robustez)

| id | achado | evidência (arquivo:linha ou comando+saída) | impacto | correção sugerida | esforço |
|---|---|---|---|---|---|
| P0-01 | 19 páginas de ADR (46% do site) recebem a mesma `meta[name="description"]` | `website/scripts/sync-docs.mjs:72-119` (linha 108 remove `> ` em vez de pular blockquotes); em `docs/architecture/adr/0001-confirmed-plugin-updates.md:3` o primeiro bloco é `> **Implementation note (2026):** ...`. Varredura em `website/dist/**/*.html` listou 19 ADRs (`0001`–`0004`, `0006`–`0013`, `0016`–`0022`) com descrição idêntica: `"Implementation note (2026): runtime now lives in Blood — see ADR 0023."` | Quebra o objetivo P1-08 de descrições SEO/OG únicas por página em quase metade das rotas do site | Pular linhas de blockquote de nota (ex.: `/^>\s*(?:\*\*)?Implementation note\b/i` ou blockquotes iniciais) em `descriptionOf()` e adicionar asserção em `website/tests/dist.test.ts` proibindo descrições duplicadas entre páginas de docs | S |
| P0-02 | Foco escapa do diálogo modal de busca (`SearchDialog`) nos docs | Teste ao vivo Playwright contra `website/dist` em `/zerodeck/docs/` após abrir `#nd-sidebar button[data-search-full]`: `Tab 1` → `BUTTON "ESCClose Search"` (`inDialog: true`); `Tab 2` → `SPAN` (`inDialog: false`, `dialogPresent: true`); `Tab 3` → `BODY`; `Tab 4` → `A "Skip to Content"`; `Tab 5` → `A "ZeroDeck"`; `Tab 6` → `BUTTON` da sidebar | Viola gestão de foco em modal (WCAG 2.4.3 / ARIA Dialog Pattern): usuário de teclado navega por trás do overlay com o diálogo aberto | Verificar interação do lazy `<Suspense>` em `website/src/components/search.tsx:6-15` com o focus trap do `SearchDialog` do Fumadocs/Radix (ou montar o portal/trap corretamente quando aberto) e adicionar teste de focus trap (`Tab` ciclando dentro de `[role="dialog"]`) em `website/tests/ux.spec.ts` | M |
| P0-03 | Botões secundário, copy e source ainda usam bordas de 1,14–1,43:1 (<3:1); token dark `--color-fd-control-border` sobre `--color-fd-accent` dá **2,9955:1** | `website/src/styles/global.css:212` (`.zd-docs-source`: `border: 1px solid var(--color-fd-border)` → **1,43:1** claro / **1,14:1** escuro sobre `card`); `website/src/pages/index.astro:596` (`.zd-button-secondary`: `--color-fd-border` → **1,35:1** claro / **1,17:1** escuro sobre `bg`); `website/src/pages/index.astro:683` (`.zd-copy-button`: `--zd-code-border` → **1,30:1** claro / **1,16:1** escuro sobre `--zd-code-bg`). `website/src/styles/global.css:84`: `#806066` vs `--color-fd-accent` (`#34141c`) = **2,9955:1** | Falha WCAG 1.4.11 (3:1 não-textual) nos controles delineados da landing e dos docs; o token dark `#806066` não cobre `accent` puro sem margem | Trocar as bordas de `.zd-docs-source`, `.zd-button-secondary` e `.zd-copy-button` para `var(--color-fd-control-border)`, e ajustar `.dark { --color-fd-control-border }` de `#806066` para `#85656b` (calculado: `bg` 3,92:1, `card` 3,82:1, `muted` 3,69:1, `accent` **3,22:1**). Estender o teste de contraste em `ux.spec.ts` para incluir `accent` e esses três botões | S |
| P0-04 | Teste de regiões roláveis em `320px/360px` não valida o que afirma | `website/tests/ux.spec.ts:392-399`: coleta `{ scrollWidth, clientWidth }` de `.zd-docs-body [tabindex="0"]` em `scrollables`, mas executa apenas `expect(scrollables.length).toBeGreaterThan(0)` — nunca verifica que áreas com overflow real possuem `tabindex="0"` | Passa por acidente mesmo se uma tabela/bloco largo perder `tabindex="0"` ou não houver overflow verificado | Verificar `document.querySelectorAll('.zd-docs-body table, .zd-docs-body pre')` garantindo que todo wrapper com `scrollWidth > clientWidth` tenha `tabindex="0"` (ou `scrollables.some((s) => s.scrollWidth > s.clientWidth)`) | S |

### P1 — qualidade / UX que se nota

| id | achado | evidência (arquivo:linha ou comando+saída) | impacto | correção sugerida | esforço |
|---|---|---|---|---|---|
| P1-01 | `website/tests/serve-dist.mjs` serve `.png` como `application/octet-stream` | `website/tests/serve-dist.mjs:7-16` não mapeia `.png`. Teste ao vivo: `GET /zerodeck/docs/assets/og-image.png` retornou `200`, `content-type: application/octet-stream`. `ux.spec.ts:500-502` só testa `ok()` | Servidor de teste diverge de produção (GitHub Pages serve `image/png`); testes não pegam regressão de MIME nem validam dimensões no `dist` servido | Adicionar `'.png': 'image/png'` em `serve-dist.mjs` e checar `content-type` + cabeçalho PNG em `ux.spec.ts` (ou ler `website/dist/docs/assets/*.png` em `dist.test.ts`, não só `docs/assets/*.png`) | S |
| P1-02 | Scripts inline de tema duplicados nos docs e script de tema em `<head>` não minificado em todas as 41 páginas | Em `website/dist/docs/index.html`: rodam **dois** scripts de tema (`Layout.astro:69-128`, 2.251 B inline, + script do `RootProvider`/Fumadocs, 560 B inline). Total de `2.251 B × 41 = 92,3 KB` brutos repetidos no `dist` | Execução redundante no primeiro paint dos docs e ~92 KB de HTML desnecessário no `dist` (bloqueante em `<head>`) | Minificar o script inline de `Layout.astro` (cai para ~700 B) e evitar duplicar lógica de tema com o `RootProvider` quando `chrome={false}` | S |
| P1-03 | `aria-live="polite"` excessivo e acoplado ao `<button>` em todos os headings dos docs | `website/src/components/mdx.tsx:64-66`. Em `website/dist/docs/architecture/wire-protocol/index.html` há **16** nós com `aria-live="polite"` (15 botões de âncora). Em falha de clipboard, `copyAnchor()` (`mdx.tsx:30-46`) falha em silêncio (sem fallback nem feedback) | Leitores de tela tratam `aria-live` em `<button>` de forma inconsistente; 15 regiões vivas por página geram ruído; erro de cópia não é comunicado | Remover `aria-live="polite"` de cada botão e usar uma única região `role="status" aria-live="polite"` compartilhada na página; replicar o helper de cópia com feedback/erro | S |
| P1-04 | Lógica de cópia com fallback/erro/timer duplicada entre landing e `/download/` | `website/src/components/InstallSelector.astro:186-226` e `website/src/pages/index.astro:395-451` reimplementam `navigator.clipboard.writeText`, fallback `createRange` + `execCommand('copy')`, mensagens de erro e timeout de 2 s separadamente | Risco de divergência de comportamento/copy e manutenção dupla (a landing já difere levemente: `data-copied` vs só `textContent` e limpeza de timer ao mudar o comando) | Extrair helper compartilhado em `website/src/lib/clipboard.ts` (sem dependências) e reusar em `index.astro` e `InstallSelector.astro` | S |
| P1-05 | 31 avisos do Biome em `global.css` (9 `noImportantStyles` + 22 `noDescendingSpecificity`) | `pnpm --dir website exec biome check --max-diagnostics=50 .` reportou `Found 31 warnings` (`9` `lint/complexity/noImportantStyles` nas linhas `969-972, 990, 996, 1100, 1130, 1188` e `22` `lint/style/noDescendingSpecificity` a partir da linha `793`) | Degrada o sinal do lint (esconde avisos futuros) e cria ordem de cascata frágil em `global.css` | Reordenar seletores e remover `!important` desnecessários (preferir `@layer` ou seletores com especificidade equivalente no bloco de reduced motion) | S |
| P1-06 | Lacunas de cobertura nos novos testes (`ux.spec.ts`) frente ao audit | Não há testes para: (a) busca em loading/erro/vazio (só verificamos vazio manualmente); (b) restauração de foco/trap no `SearchDialog` (que teria pego P0-02); (c) confirmação de lazy-load do chunk `search-dialog.*.js`; (d) alvos de 44 px na landing (`.zd-copy-button`/`.zd-inline-link`) e em viewport mobile (`320px/360px`); (e) descrições duplicadas entre páginas | Regressões reais (como P0-01 e P0-02) passam pela suíte sem falhar | Adicionar testes determinísticos cobrindo esses 5 pontos em `ux.spec.ts` e `dist.test.ts` | M |
| P1-07 | Tabela de JS do PR omite ~5 KB de `<script>` inline por rota | `website/dist/download/index.html` contém `2.251 B` (tema) + `2.736 B` (`InstallSelector` inlinado como `<script type="module">`) = **4.987 B** inline não somados nos `16.8 KB` reportados pelo PR; `index.html` contém `2.251 B` + `1.515 B` = **3.766 B** | Não muda a conclusão de ganho (~220 KB economizados), mas subestima o JS real entregue ao navegador em ~30% em `/download/` | Registrar scripts inline na metodologia de medição ao comparar antes/depois | S |
| P1-08 | `main p a:not(.zd-inline-link):not(.zd-button)` e `.zd-docs-body a:not([data-card])` usam `display: inline-block` | `website/src/styles/global.css:1158-1163`: força links inline de prosa a `display: inline-block; padding-block: 0.1875rem` | Links longos com quebra de linha deixam de fluir inline no parágrafo e criam caixas retangulares em vez de sublinhado contínuo | Manter `display: inline` em links dentro de prosa (WCAG 2.5.8 isenta links inline em blocos de texto da regra de 24 px) e aplicar `min-height` só em ações isoladas | S |
| P1-09 | `generate-badge.mjs --check` não está conectado ao `tools/check-version.sh` / `just deny` | `website/package.json:12` roda `node scripts/generate-badge.mjs --check`, mas `just deny` (`check-graph`, `check-license`, `check-version`) não valida `docs/assets/badge-blood.svg` | Um bump de `toolchain` em `workspace.blood` passa em `just deny` e só falha quando o job `website` roda | Chamar o `--check` no `tools/check-version.sh` (ou em `_toolchain-sync` do `justfile`), alinhando ao plano de `notes/brand-surface.md` | S |

### P2 — higiene

| id | achado | evidência (arquivo:linha ou comando+saída) | impacto | correção sugerida | esforço |
|---|---|---|---|---|---|
| P2-01 | `docs/assets/logo.svg` sem newline final | Inspecção direta do arquivo (`logo.svg ends with newline: false`); viola `.editorconfig` (LF + trailing newline) | Higiene de diff/editor | Adicionar `\n` ao final de `docs/assets/logo.svg` | S |
| P2-02 | `docs/assets/banner-dark.svg` e `banner-light.svg` ainda duplicam inline `HEX_PATH` e `Z_PATH` (e têm `#ff3b58`/`#8f0d1e` fora dos tokens CSS) | `docs/assets/banner-dark.svg:5,30-32`, `docs/assets/banner-light.svg:6,30-32`; `logo.svg` usa `fill-rule="evenodd"`, banners omitem `fill-rule` (inofensivo para esses polígonos) | Sem gerador único para banners, mas `website/tests/brand.test.ts` já trava as strings exatas contra drift | Opcional: estender `generate-badge.mjs` para gerar banners a partir de `logo.svg` se houver futura revisão de arte | M |
| P2-03 | CSS duplicado entre `index.astro` e `global.css` | `.zd-inline-link` definida em `website/src/pages/index.astro:705-722` **e** `website/src/styles/global.css:1138-1156`; `@media (prefers-reduced-motion: reduce)` em `index.astro:786-797` repete regras já globais em `global.css:960-998` | Código morto / manutenção dupla | Manter `.zd-inline-link` e reduced-motion apenas em `global.css` | S |
| P2-04 | Token `--zd-accent-hover` definido e sem nenhum uso | Busca em `website/src`: 2 ocorrências (`:root` e `.dark` em `global.css:31,70`), zero `var(--zd-accent-hover)` | Token morto | Remover ou usar nos estados `:hover` | S |
| P2-05 | Título do overview dos docs repete a marca: `ZeroDeck documentation — ZeroDeck` | `website/dist/docs/index.html` (`<title>ZeroDeck documentation — ZeroDeck</title>`); `website/src/pages/docs/[...slug].astro:32` | Item P2-08 do audit não tratado | Omitir sufixo ` — ZeroDeck` quando `title` já começa com `ZeroDeck` | S |
| P2-06 | Heading de `Unreleased` no changelog renderiza colchetes literais `[Unreleased]` | `website/dist/changelog/index.html`: `<h2 id="unreleased">[Unreleased]</h2>` | Estética menor | Sem problema funcional; opcionalmente remover `[...]` no `renderMarkdown` ou no `CHANGELOG.md` quando o release train rodar | S |
| P2-07 | `website/src/lib/markdown.ts:63` não filtra esquemas perigosos (`javascript:`) em links | `renderInline()` aceita qualquer `rawUrl` em `[texto](url)` sem allowlist de esquema | Seguro hoje porque consome apenas `CHANGELOG.md` versionado, mas frágil se reusado com entrada externa | Restringir URLs a `https:`, `http:`, `mailto:`, `#`, `/` ou caminhos relativos | S |
| P2-08 | `website/src/components/mdx.tsx:107-111` embrulha `h1`–`h6` em `<div class="zd-anchor-heading">` (mas `h1` não costuma aparecer no corpo MDX) | `website/src/components/mdx.tsx:107-111`; `global.css:789-793` estiliza `h2/h3/h4 > a`, não `h5/h6` | Consistência menor em níveis profundos | Estender CSS para `h5, h6` ou omitir âncora de `h1` | S |

## Contraste recalculado (WCAG 2.1)

Fórmula `(L1 + 0,05) / (L2 + 0,05)` com luminância relativa sRGB linearizada e misturas `color-mix(in oklab, ...)` em Oklab, lidos diretamente de `website/src/styles/global.css:27-93` e dos SVGs de marca (`#c1121f`, `#1a0a0d`, `#f4e9ea`, `#0a0507`).

| Par | Claro | Escuro | Mínimo | Veredito |
|---|---:|---:|---:|---|
| `--color-fd-control-border` sobre `bg` (`#8a6a70` / `#806066`) | 4,53:1 | 3,65:1 | 3:1 | PASS |
| `--color-fd-control-border` sobre `card` | 4,80:1 | 3,55:1 | 3:1 | PASS |
| `--color-fd-control-border` sobre `muted` | 4,19:1 | 3,43:1 | 3:1 | PASS |
| `--color-fd-control-border` sobre `accent` (`#fde7e9` / `#34141c`) | 4,06:1 | **2,9955:1** | 3:1 | PASS claro / **FAIL escuro** (P0-03) |
| `.zd-choice:hover` borda (`mix(zd-accent 45%, control-border)`) sobre `card` | 6,02:1 | 3,84:1 | 3:1 | PASS |
| `.zd-theme-toggle:hover` / `.zd-outline-action:hover` borda sobre `accent` | 5,10:1 | 3,24:1 | 3:1 | PASS |
| `.zd-choice[data-selected="true"]` borda (`primary`) sobre `card` / `accent` | 8,02 / 6,79:1 | 5,37 / 4,53:1 | 3:1 | PASS |
| `.zd-choice[data-selected="true"]` texto (`fg`) / desc (`muted-fg`) sobre `accent` | 16,13 / 6,19:1 | 14,01 / 5,40:1 | 4,5:1 | PASS |
| Placeholder (`--color-fd-muted-foreground`) sobre `bg` / `card` | 6,90 / 7,31:1 | 6,58 / 6,41:1 | 4,5:1 | PASS |
| Anel de foco (`--color-fd-ring`) sobre `bg` / `card` / `muted` / `accent` | 7,57 / 8,02 / 7,00 / 6,79:1 | 4,31 / 4,20 / 4,05 / 3,54:1 | 3:1 | PASS |
| `--color-fd-primary-foreground` sobre `primary` (botões primários / check selecionado) | 7,30:1 | 5,51:1 | 4,5:1 | PASS |
| `.zd-button-primary:hover` sobre `bg` | 8,35:1 | 6,43:1 | 4,5:1 | PASS |
| Botão copiar `/download` `hover:opacity-90` sobre `card` / `bg` | 6,12 / 6,19:1 | 4,64 / 4,62:1 | 4,5:1 | PASS (escuro no limite) |
| `.zd-docs-source` borda (`--color-fd-border`) sobre `card` | **1,43:1** | **1,14:1** | 3:1 | **FAIL** (P0-03) |
| `.zd-button-secondary` borda (`--color-fd-border`) sobre `bg` | **1,35:1** | **1,17:1** | 3:1 | **FAIL** (P0-03) |
| `.zd-copy-button` borda (`--zd-code-border`) sobre `--zd-code-bg` | **1,30:1** | **1,16:1** | 3:1 | **FAIL** (P0-03) |
| `.zd-anchor-button` em `@media (hover: none)` (`opacity: 0.65`) sobre `bg` | 3,06:1 | 3,29:1 | 3:1 | PASS (claro no limite) |
| Badge Blood `#f4e9ea` sobre `#c1121f` (esq.) / `#1a0a0d` (dir.) | 5,24 / 16,18:1 | 5,24 / 16,18:1 | 4,5:1 | PASS |
| Logo Emblema Z `#c1121f` sobre fundo `#0a0507` | 3,25:1 | 3,25:1 | 3:1 | PASS (gráfico) |

Nota: todos os pares de **texto** e o anel de foco passam AA nos dois temas. Os números do PR se sustentam para `control-border` sobre `bg`/`card`/`muted` e para `placeholder`; a lacuna real é em `.zd-docs-source`/`.zd-button-secondary`/`.zd-copy-button` e no caso de `control-border` dark sobre `accent` (`2,9955:1`).

## Performance medida (`website/dist`, `gzip level: 9`)

| Métrica | PR #134 informa | Medição independente | Status |
|---|---:|---:|---|
| `/download/` JS externo (raw / gz) | 16,8 KB / 6,1 KB (2 arquivos) | 16,8 KB / 6,1 KB (2 arquivos) | Confere (+ **4,99 KB** inline — P1-07) |
| Landing `/` JS externo (raw / gz) | — | 16,8 KB / 6,1 KB (2 arquivos) | Confere (+ **3,77 KB** inline) |
| Docs `/docs/` + `wire-protocol` JS eager (raw / gz) | 525,8 KB / 175,0 KB (8 arquivos) | 525,8 KB / 175,0 KB (8 arquivos) | Confere |
| Chunk lazy `search-dialog.*.js` (raw / gz) | ~115 KB | 112,3 KB / 38,1 KB | Confere (0 req antes de abrir busca, 1 ao abrir) |
| Landing HTML (raw / gz) | 27,1 KB / 6,3 KB | 27,2 KB / 6,3 KB | Confere |
| `/download/` HTML (raw / gz) | 17,3 KB / 5,1 KB | 17,3 KB / 5,1 KB | Confere |
| `/changelog/` HTML (raw / gz) | 30,0 KB / 8,3 KB | 30,0 KB / 8,3 KB | Confere |
| Total HTML (41 páginas, raw / gz) | 10257,1 KB / 1144,7 KB | 10259,8 KB / 1146,7 KB | Confere (pequena variação de revision/build) |
| Total JS emitido (12 arquivos, raw / gz) | 738,1 KB / 244,5 KB | 738,1 KB / 244,5 KB | Confere |
| Total CSS emitido (2 arquivos, raw / gz) | 135,1 KB / 22,5 KB | 135,1 KB / 22,5 KB | Confere (`Layout.css` 127,8 KB + `index.css` 7,3 KB) |
| Fontes `.woff2` (2 arquivos) | — | 52,5 KB (sem duplicação) | Ok |
| PNGs (3 arquivos) | — | 82,6 KB (`og-image.png` 79.943 B, `apple-touch-icon.png` 3.780 B, `favicon-32x32.png` 905 B) | Ok |

### JS inline por rota (P1-07 — remedição no `website/dist` atual)

Os totais de "JS externo" acima/na tabela do PR contam apenas `<script src>`/`.js` externos; os
`<script>` inline entregues em cada HTML não entram nesses números. A medição do `website/dist`
atual (41 páginas HTML, somando o conteúdo textual de todo `<script>` sem `src`, excluindo apenas
`application/json`/`ld+json`, em bytes UTF-8 crus) dá:

| Rotas | `<script>` inline por rota | Composição |
|---|---:|---|
| `/`, `/download/`, `/changelog/`, `/404.html` (4) | 909 B (511 B gz) | bootstrap de tema do `Layout.astro` |
| 37 rotas `/docs/**` | 5.612 B (2.276 B gz) | 135 B `Astro.load` + 4.917 B runtime `astro-island` injetado por `client:load` + 560 B script de tema do Fumadocs (o tema do `Layout.astro` é omitido com `chrome={false}`) |
| Total das 41 páginas | 211.280 B (~206,3 KiB) | 4 × 909 + 37 × 5.612 |

Observação: os valores antigos do review (2.251 B do tema + 1.515–2.736 B de script da página em
`/`/`/download/`) eram do build anterior aos fixes do merge (`#134`); no `bd8f4a4` o tema inline
foi minificado (909 B) e os scripts de módulo das páginas passaram a ser externos. Ao comparar JS
"antes/depois", somar os inline medidos acima aos externos da rota.

## Verificações que passaram

- **`just docs-links`**: `documentation links ok: /workspace` (exit 0).
- **`just deny`**: `check-graph: ok (43 pacotes)`, `check-license: ok (5 dependencias travadas, licencas e origens verificadas)`, `check-version: ok (0.1.7)` (exit 0).
- **Build & Typecheck (`ZERODECK_NATIVE=1 just check-website` — lint, check, build, node tests)**: `pnpm --dir website lint` exit 0 (com 31 avisos), `generate-badge.mjs --check` ok, `sync-docs.mjs` ok, `astro sync` + `tsc --noEmit` ok, `astro build` ok, **25/25** testes unitários Node verdes (inclui `brand.test.ts`, `markdown.test.ts`, `dist.test.ts`, `sync-docs.test.ts`, `remark-links.test.ts`, `install.test.ts`). *Nota de ambiente:* `just check-website` em Docker falhou em `mkdir /workspace/website/.generated` (`EACCES`) porque o diretório foi montado como `root`; rodar o Playwright isolado com `--output /tmp/pw-results` no container passou 100%.
- **Playwright no container Docker** (`pnpm --dir website exec playwright test --output /tmp/pw-results`): **38/38** testes verdes em 28,0 s (`site.spec.ts` 19 + `ux.spec.ts` 19).
- **Lazy-load real da busca**: requisição de `search-dialog.*.js` em `/zerodeck/docs/` = `0` antes do clique, `1` após clicar no botão de busca. Estado vazio exibe `"No results"`.
- **Drawer mobile (`390×844`)**: `Escape` fecha `#nd-sidebar-mobile` e devolve o foco ao botão `Open Sidebar`.
- **Zoom 200% (`640×360`)**: `0 px` de overflow horizontal em `/`, `/download/`, `/changelog/`, `/docs/` e `/docs/architecture/wire-protocol/`.
- **`/download/` sem JavaScript**: comando de instalação `stable` renderizado e visível (`SSR`).
- **Persistência de tema**: `localStorage.theme = 'light'` prevalece sobre `prefers-color-scheme: dark` ao carregar `/` diretamente.
- **`lang="en"`**: presente em todas as páginas verificadas (incluindo `/docs/architecture/wire-protocol/`).
- **Changelog semântico**: `0` ocorrências de `**`, `*`, `crase`, `]`+`(`, `<pre>` ou `<h1>` duplicado dentro de `.zd-changelog`; `8` `<h2>`, `13` `<h3>`, todos os 3 links relativos (`ADR 0023`, `ADR 0024`, `docs/migration/final-report.md`) reescritos para `https://github.com/ygorsimoes/zerodeck/blob/main/...`.
- **Landing backticks**: `Native core` renderiza `<code>std</code>` e `<code>pkg/http</code>` sem crases literais.
- **Heading anchor names**: `wire-protocol` tem `15` `.zd-anchor-heading` e `0` `<button>` dentro de `<h1>`–`<h6>`.
- **SEO básico & 404**: `robots.txt` com `Sitemap: https://ygorsimoes.github.io/zerodeck/sitemap-index.xml`; `404.html` com `<meta name="robots" content="noindex">` e sem `<link rel="canonical">`; `og-image.png` (`1200×630`), `apple-touch-icon.png` (`180×180`) e `favicon-32x32.png` (`32×32`) são PNGs reais com assinaturas e dimensões válidas.
- **Afirmação P1-11 (`install.sh`)**: conferido `deploy/update/install.sh:145-147` (`--channel`, `--version|--pr`, `--beta|--full`), `:241-249` (encaminhamento para `zerodeck-install`) e `apps/installer/cli.blood:422-455`; `CHANGELOG.md` está agora alinhado ao código real e ao guia Steam Deck.
- **Marca Emblema (#133)**: `docs/assets/logo.svg`, `banner-dark.svg`, `banner-light.svg`, `badge-blood.svg`, `website/scripts/generate-badge.mjs`, `website/src/lib/blood-version.ts` e `website/tests/brand.test.ts` íntegros, determinísticos e com contraste AA (`5,24:1` / `16,18:1` no badge; `3,25:1` gráfico no Z sobre `#0a0507`).

## Must-fix antes do merge

1. **(P0-01)** Em `website/scripts/sync-docs.mjs`, fazer `descriptionOf()` pular blockquotes de nota (`> **Implementation note (2026):** ...`) e adicionar asserção em `website/tests/dist.test.ts` falhando se duas ou mais páginas de docs tiverem a mesma `meta[name="description"]`.
2. **(P0-02)** Corrigir o focus trap do `SearchDialog` nos docs (impedir `Tab` de sair de `[role="dialog"]` para `Skip to Content`/`BODY`/sidebar enquanto aberto) e adicionar teste de focus trap em `website/tests/ux.spec.ts`.
3. **(P0-03)** Trocar as bordas de `.zd-docs-source` (`global.css:212`), `.zd-button-secondary` (`index.astro:596`) e `.zd-copy-button` (`index.astro:683`) para `var(--color-fd-control-border)`, subir `.dark { --color-fd-control-border }` para `#85656b` (`3,22:1` sobre `accent`) e cobrir `accent` + esses botões no teste de contraste de `ux.spec.ts`.
4. **(P0-04)** Consertar a asserção morta de `scrollables` em `website/tests/ux.spec.ts:392-399` para verificar efetivamente `tabindex="0"` nos wrappers com `scrollWidth > clientWidth`.

## Não é problema

- **`docs/assets/badge-blood.svg` e `banner-light.svg` copiados para `website/public/docs/assets/` sem uso no site:** comportamento intencional da cópia genérica de `docs/assets/` em `website/scripts/sync-docs.mjs:196-212`; mantém URLs estáveis e não adiciona bytes ao HTML/JS/CSS das rotas.
- **Reprodução do script de `logo.svg` dentro de `banner-*.svg` sem `fill-rule="evenodd"`:** ambos os caminhos (hexágono e Z) são polígonos simples sem auto-interseção, então `nonzero` e `evenodd` renderizam de forma idêntica.
- **Docs continuarem usando `client:load`:** como documentado na descrição do PR, `client:idle` atrasou a hidratação o bastante para deixar o toggle imediato flaky; `/download/` já está livre de React e `SearchDialog` carrega sob demanda.
- **Nota de implementação em `website/tests/site.spec.ts:132-143` vs `ux.spec.ts:70-96`:** ambos verificam `"Skip to Content"` com `C` maiúsculo porque esse é o texto literal emitido pelo Fumadocs nos docs, diferente do `"Skip to content"` do shell próprio em `Layout.astro:134`.
- **`og-image.png` retornado como `application/octet-stream` pelo `serve-dist.mjs`:** em produção (GitHub Pages) `.png` é servido como `image/png`; o defeito é apenas do servidor estático de teste (listado em P1-01).
