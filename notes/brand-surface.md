# Mapa da superfície de marca do ZeroDeck

Levantamento read-only do worktree em `2026-12-26` (base `main` em `8f4e06b`), antes de
qualquer substituição do logotipo. O único arquivo criado por esta auditoria é este
`notes/brand-surface.md`; nenhum asset ou arquivo de produção foi alterado.

## 1. Inventário de assets

### 1.1 Arquivos de marca versionados

| Arquivo | Dimensões / viewBox | Tamanho | Origem | Onde é usado |
|---|---:|---:|---|---|
| `docs/assets/logo.svg` | `152×152`, `viewBox="0 0 152 152"` | 1.022 B | SVG estático original; **não** há gerador no repositório; usa `<linearGradient id="zd-logo-blood">`, `<mask id="zd-logo-gap">`, dois `<rect>` e `<line>` (`docs/assets/logo.svg:1-19`) | `docs/README.md:3` (`<img src="assets/logo.svg" ... width="88">`); favicon do site em `website/src/layouts/Layout.astro:24`; cabeçalho da landing em `website/src/pages/index.astro:87`; overview dos docs em `website/src/components/docs.tsx:128-136` (o HTML cru do README é descartado pelo pipeline Markdown, por isso o logo é renderizado de novo em React); cópia geral de `docs/assets` em `website/scripts/sync-docs.mjs:84-85,139-155`; reescrita de links em `website/src/lib/remark-links.ts:122-127` |
| `docs/assets/banner-dark.svg` | `880×240`, `viewBox="0 0 880 240"` | 31.088 B | SVG estático original; texto do banner foi convertido em `<path>` outlines; **duplica inline a geometria do logo** (`docs/assets/banner-dark.svg:4-8,35-43`); os paths de texto ocupam `docs/assets/banner-dark.svg:44-54` | `README.md:4` (`prefers-color-scheme: dark`) e fallback `README.md:6`; `og:image` do site em `website/src/layouts/Layout.astro:14,29` (sempre a variante dark) |
| `docs/assets/banner-light.svg` | `880×240`, `viewBox="0 0 880 240"` | 31.102 B | SVG estático original; mesma cópia inline do logo (`docs/assets/banner-light.svg:4-8,35-43`), texto em outlines (`docs/assets/banner-light.svg:44-54`) | Somente `README.md:5` (`prefers-color-scheme: light`); não é usado como `og:image` |
| `docs/assets/badge-blood.svg` | `98×20`, `viewBox="0 0 98 20"` | 516 B | SVG estático mantido à mão; a versão `0.0.22` está cravada em `aria-label`, `<title>` e `<text>` (`docs/assets/badge-blood.svg:1-2,9`) | `README.md:16` (`[![Blood](docs/assets/badge-blood.svg)](workspace.blood)`); também acaba copiado para `website/public/docs/assets/` pela cópia genérica de `sync-docs.mjs:139-155`, embora nenhum código do site o referencie |

Total dos quatro SVGs de marca: **63.728 B**. Todos são arquivos estáticos versionados:
`git ls-files docs/assets` lista exatamente esses quatro arquivos.

### 1.2 Outros ativos visuais

| Arquivo | Tamanho | Origem / licença | Uso |
|---|---:|---|---|
| `website/src/assets/fonts/space-grotesk-latin.woff2` | 22.288 B | Fonte local Space Grotesk; licença SIL OFL 1.1 em `website/src/assets/fonts/licenses/OFL-SpaceGrotesk.txt:1-5` | Carregada em `@font-face` em `website/src/styles/global.css:5-14`; variável `--zd-font-sans` em `website/src/styles/global.css:32-39`; aplicada ao `body` em `website/src/styles/global.css:97-100` |
| `website/src/assets/fonts/jetbrains-mono-latin.woff2` | 31.432 B | Fonte local JetBrains Mono; licença SIL OFL 1.1 em `website/src/assets/fonts/licenses/OFL-JetBrainsMono.txt:1-5` | Carregada em `@font-face` em `website/src/styles/global.css:16-25`; variável `--zd-font-mono` em `website/src/styles/global.css:35-39`; usada por `code/kbd/pre/samp` (`website/src/styles/global.css:118-123`), código de docs e terminal (`website/src/pages/index.astro:630,741`) |

Não há favicon `.ico`/`.png`, `og:image` como PNG/JPG, nem qualquer imagem raster em `docs/`,
`website/` ou `.github/`. O favicon é o próprio `logo.svg` (`Layout.astro:24`) e o `og:image`
é o próprio `banner-dark.svg` (`Layout.astro:14`). Também não há imagens em
`.github/ISSUE_TEMPLATE` ou no template de PR.

Além desses arquivos, existem SVGs inline de ícones utilitários no código (não são logotipo e
não vivem em `docs/assets`): os seis ícones de features em `website/src/pages/index.astro:19,25,31,37,43,49`,
ícones de interface em `website/src/pages/index.astro:124-135,176-187,191-202,206-217,258-270`,
setas/checks do docs em `website/src/components/docs.tsx:68-82,147-159` e o allowlist de
ícones de sidebar em `website/src/lib/source.ts:14-49`.

## 2. Cadeia de geração

### 2.1 Como `website/.generated/`, `website/public/docs/assets/` e `website/dist/` nascem

1. `website/scripts/sync-docs.mjs` define a allowlist de documentos canônicos em
   `defaultSources` (`website/scripts/sync-docs.mjs:8-18`) e os caminhos de saída em
   `syncDocs` (`:78-86`): markdown gerado em `website/.generated/content/docs`, manifesto em
   `website/.generated/docs-manifest.json` e assets em `website/public/docs/assets`.
2. Depois de limpar/gerar markdown e manifesto (`website/scripts/sync-docs.mjs:110-137`), o
   script **remove e recria** `website/public/docs/assets` (`:139-140`) e copia toda entrada
   não-oculta de `docs/assets` recursivamente (`:141-155`). Portanto sim: o build do site copia
   `docs/assets/` para `website/public/docs/assets/`, e o Astro publica essa pasta em
   `website/dist/docs/assets/`.
3. `website/package.json:9-13` encadeia `sync-docs.mjs` em `dev`, `build` e `check`:
   - `dev`: `node scripts/sync-docs.mjs && astro dev --host 0.0.0.0` (`website/package.json:9`);
   - `build`: `node scripts/sync-docs.mjs && astro build` (`website/package.json:10`);
   - `check`: `node scripts/sync-docs.mjs && astro sync && tsc --noEmit --runExternalCode`
     (`website/package.json:12`);
   - `test`: `node --test tests/install.test.ts ... && playwright test` (`website/package.json:13`)
     — não roda o `sync-docs` por conta própria; depende do `build` anterior.
4. O watcher de desenvolvimento também observa `docs/assets` e re-executa `sync-docs.mjs`
   (`website/astro.config.mjs:18-29,31-41,46-64`).
5. `website/src/lib/source.ts:52-58` carrega `localMd` a partir de `.generated/content/docs`; não
   existe `website/content/` — o conteúdo do site é o markdown canônico de `docs/` e raiz
   convertido pelo `sync-docs`.

### 2.2 O que é ignorado e não versionado

`.gitignore:34-41` ignora:

- `website/.astro/` (`:35`);
- `website/.source/` (`:36`);
- `website/.generated/` (`:37`, inclui `docs-manifest.json` e markdown gerado);
- `website/dist/` (`:38`, saída estática não versionada);
- `website/test-results/` (`:39`) e `website/playwright-report/` (`:40`);
- `website/public/docs/assets/` (`:41`, cópia gerada dos assets).

Confirmação: `git ls-files docs/assets website/public website/dist` só retorna os quatro SVGs
versionados em `docs/assets/`; `git check-ignore -v` confirma `.gitignore:37`, `:38` e `:41`
para `.generated`, `dist` e `public/docs/assets`. O `website/dist` é artefato de CI/Pages,
nunca commitado (`pages.yml:32-34` faz upload de `website/dist`).

Para regenerar os assets/documentos e os artefatos estáticos:

```bash
# cobre apenas a cópia docs/assets -> website/public/docs/assets e o markdown gerado
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc 'pnpm --dir website exec node scripts/sync-docs.mjs'

# regeneração completa (sync-docs + astro build -> website/dist)
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc 'pnpm --dir website build'
# equivalente via recipe: just website-build (roda dentro do container dev por padrão)
```

Para conferir (lint, typecheck, build, testes unitários e Playwright):

```bash
just check-website
# o recipe roda no container dev e chama:
# pnpm --dir website lint && pnpm --dir website check && pnpm --dir website build && pnpm --dir website test
# (ver justfile:150-153 e justfile:943-965)
```

Equivalentes diretos em Docker, caso as dependências já estejam instaladas no volume
`website-node-modules` (senão rode o `pnpm install --frozen-lockfile --filter
@zerodeck/website... --filter ".>@biomejs/biome" --config.confirmModulesPurge=false` de
`justfile:943-944`):

```bash
docker compose --profile dev run --rm --no-deps -T dev sh -lc \
  'pnpm --dir website lint && pnpm --dir website check && pnpm --dir website build && pnpm --dir website test'
```

Para checar apenas os links relativos/âncoras dos documentos (inclusive imagens HTML do
README e `docs/README.md`), use `just docs-links` (receita pública `justfile:197-200`; implementação
`justfile:832-834` chamando `zerodeck-release docs-links check ...`).

### 2.3 Recipes e CI que regeneram/checam

- `check-website` (`justfile:150-153`) → `_website-deps` (`:943-944`), `_website-lint`
  (`:952-953`), `_website-check` (`:956-957`), `_website-build` (`:960-961`) e
  `_website-test` (`:964-965`).
- `website-build` (`justfile:166-167`) → `_website-deps` + `_website-build`.
- `test-website` (`justfile:180-181`) → `_website-deps` + `_website-build` + `_website-test`.
- `just check` agrega os passos do site em `justfile:681`.
- CI: `.github/workflows/ci.yml:127-139` (job `website`) roda
  `ZERODECK_NATIVE=1 just check-website`; `.github/workflows/pages.yml:29-34` roda o mesmo em
  push para `main` e publica `website/dist`. O smoke de deploy (`pages.yml:50-61`) só testa
  páginas e um asset JS, não imagens/SVGs.
- `sync-docs` é testado em `website/tests/sync-docs.test.ts`; o build estático é conferido por
  `website/tests/dist.test.ts` + `website/scripts/check-dist.mjs`.

## 3. Tokens de cor e tipografia

`website/src/styles/global.css` importa Tailwind v4 e os presets do Fumadocs
(`website/src/styles/global.css:1-3`) e é importado globalmente em
`website/src/layouts/Layout.astro:5`. O tema é controlado por `:root` (light, linhas 27-63) e
`.dark` (linhas 65-91), mais overrides de sidebar (linhas 512-519 e 565-571).

### 3.1 Tokens light (`:root`)

| Token | Hex | Definição | Onde aparece |
|---|---:|---|---|
| `--zd-accent` | `#9f1239` | `global.css:30` | Gradientes do `body` e `.zd-landing` (`global.css:102-112,144-155`), seleção (`:125-128`), hover/links de docs, bordas/quote (`:328-338,455-460`), cards/badges/botões da landing (`index.astro:456,502-503,548-566,704-705,716-717,745-746`) |
| `--zd-accent-hover` | `#be123c` | `global.css:31` | Definido, mas não há nenhum `var(--zd-accent-hover)` no código atual (busca em `website/src` = 0 ocorrências); é um token reservado/legado |
| `--zd-code-bg` | `#fbf2f3` | `global.css:42` | Fundo de blocos shiki (`global.css:385-394`) e do terminal da landing (`index.astro:595-612`) |
| `--zd-code-border` | `#e7d3d6` | `global.css:43` | Bordas de código/blocos (`global.css:387,432`; `index.astro:249,599,612,648,662-667`) |
| `--zd-shadow-card` | `rgb(26 12 14 / 0.04), rgb(159 18 57 / 0.22)` | `global.css:44` | Sombras de cards e terminal (`global.css:391`; `index.astro:159,601,696,732`) |
| `--zd-radius-md` / `--zd-radius-lg` | `0.75rem` / `1rem` | `global.css:40-41` | Arredondamento de cards, botões, code blocks (`global.css:236,336,407,472`; `index.astro:535,600,649,695`) |
| `--color-fd-background` | `#fdf7f7` | `global.css:46` | `body` (`global.css:101`); utilitário `bg-fd-background` em `InstallSelector.tsx:68,90,102` |
| `--color-fd-foreground` | `#1a0c0e` | `global.css:47` | Texto base e títulos (`global.css:100,177,250,292-293,333,359,378,418`; `index.astro:85,110,165,170,172,298,312,331,348,499,548,558,633,646,693`) |
| `--color-fd-muted` | `#f8edef` | `global.css:48` | Fundos suaves/tabelas/linhas (`global.css:362,381,419,433,448`; `index.astro:611`) |
| `--color-fd-muted-foreground` | `#6b4f54` | `global.css:49` | Texto secundário (`global.css:161,203,230,371,431`; `index.astro:91,116,140,169,233,241,273,279,302,315,335,349,623`; `download.astro:9,11,16,29,40`; `404.astro:10`; `changelog.astro:12,14`; `docs.tsx:61`; `Layout.astro:36`) |
| `--color-fd-popover` | `#ffffff` | `global.css:50` | Tokens do Fumadocs/Tailwind (sem `var()` direto no source; consumido pelos componentes Fumadocs) |
| `--color-fd-popover-foreground` | `#1a0c0e` | `global.css:51` | Idem |
| `--color-fd-card` | `#ffffff` | `global.css:52` | Cards e superfícies (`global.css:206,237,259,337,362,408,419,473`; `index.astro:502,559,590-591,647,693,704,716,729-730`; classes `bg-fd-card` em `InstallSelector.tsx:27`, `changelog.astro:14,19`) |
| `--color-fd-card-foreground` | `#1a0c0e` | `global.css:53` | Callouts (`global.css:470`) |
| `--color-fd-border` | `#e7d3d6` | `global.css:54` | Bordas de cards/docs/tabelas/sidebar (`global.css:204,235,258,305,342,379,406,471,509,517`; classes `border-fd-border` em `download.astro:16,27,33`, `changelog.astro:14,19`, `404.astro` não usa borda, `Layout.astro:36`, `InstallSelector.tsx:27,41,68,90,102`) |
| `--color-fd-primary` | `#9f1239` | `global.css:55` | Links, marcadores, focus, títulos destacados (`global.css:254,269,272,366,457`; `index.astro:113,184,199,214,510,518,548-554,583,666,674,684,715,744`; `404.astro:8`, `docs.tsx:86`) |
| `--color-fd-primary-foreground` | `#fff1f2` | `global.css:56` | Texto sobre primary (`index.astro:548`; `404.astro:11`; `InstallSelector.tsx:114`) |
| `--color-fd-secondary` | `#f6e4e7` | `global.css:57` | Sidebar/Fumadocs (`global.css:600`; override em `:515`) |
| `--color-fd-secondary-foreground` | `#3f1118` | `global.css:58` | Tokens Fumadocs/Tailwind (sem `var()` direto) |
| `--color-fd-accent` | `#fde7e9` | `global.css:59` | Hover de botões (`index.astro:565,661`) e classe `bg-fd-accent` (`InstallSelector.tsx:41`, `download.astro:33`) |
| `--color-fd-accent-foreground` | `#6b0f24` | `global.css:60` | Tokens Fumadocs/Tailwind (sem `var()` direto) |
| `--color-fd-ring` | `#9f1239` | `global.css:61` | Outline de foco em `index.astro:575`; tokens Fumadocs |
| `--color-fd-overlay` | `rgb(26 12 14 / 0.32)` | `global.css:62` | Overlay de diálogos Fumadocs (sem `var()` direto) |

Overrides da sidebar light: `--color-fd-muted: #f8edef`, `--color-fd-secondary: #f6e4e7`,
`--color-fd-muted-foreground: #6b4f54` (`global.css:514-516`); gradiente de fundo
`#fffbfb → #fdf3f4` (`global.css:518`).

### 3.2 Tokens dark (`.dark`)

| Token | Hex | Definição | Onde aparece |
|---|---:|---|---|
| `--zd-accent` | `#e11d48` | `global.css:68` | Gradientes, seleção, bordas, cards e botões da landing (`global.css:105-110,127,148,220-221,258-259,333-337,387-393,451-459`; `index.astro:456,502-503,512,548-566,704-705,716-717,745-746`) |
| `--zd-accent-hover` | `#fb7185` | `global.css:69` | Definido, sem `var()` direto no source atual |
| `--zd-code-bg` | `#0d0608` | `global.css:70` | Shiki e terminal (`global.css:389`; `index.astro:598`) |
| `--zd-code-border` | `#2a1418` | `global.css:71` | Bordas de código/terminal (`global.css:387,432`; `index.astro:249,599,612,648,662-667`) |
| `--zd-shadow-card` | `rgb(0 0 0 / 0.35), rgb(0 0 0 / 0.85)` | `global.css:72` | Cards/terminal (`global.css:391`; `index.astro:159,601,696,732`) |
| `--color-fd-background` | `#0a0507` | `global.css:74` | `body` (`global.css:101`); `bg-fd-background` (`InstallSelector.tsx:68,90,102`) |
| `--color-fd-foreground` | `#f4e9ea` | `global.css:75` | Texto base/títulos e hovers (`global.css:100,138,177,219,250,292-293,333,359,378,418,486,496`; mesma lista de `index.astro` da tabela light) |
| `--color-fd-muted` | `#1a0c10` | `global.css:76` | Superfícies suaves (`global.css:362,381,419,433,448`; `index.astro:611`) |
| `--color-fd-muted-foreground` | `#a58d92` | `global.css:77` | Texto secundário (`global.css:161,203,230,371,431`; mesmas classes de `index.astro`, páginas e `docs.tsx`) |
| `--color-fd-popover` | `#12080b` | `global.css:78` | Tokens Fumadocs/Tailwind |
| `--color-fd-popover-foreground` | `#f4e9ea` | `global.css:79` | Tokens Fumadocs/Tailwind |
| `--color-fd-card` | `#12080b` | `global.css:80` | Cards/superfícies (`global.css:206,237,259,337,362,408,419,473`; `index.astro:502,559,590-591,647,693,704,716,729-730`) |
| `--color-fd-card-foreground` | `#f4e9ea` | `global.css:81` | Callouts (`global.css:470`) |
| `--color-fd-border` | `#2a1418` | `global.css:82` | Bordas (`global.css:204,235,258,305,342,379,406,471,509,517`; classes `border-fd-border` nas páginas/componentes) |
| `--color-fd-primary` | `#f43f5e` | `global.css:83` | Links/destaques (`global.css:254,269,272,366,457`; `index.astro:113,184,199,214,510,518,548-554,583,666,674,684,715,744`; `404.astro:8`; `docs.tsx:86`) |
| `--color-fd-primary-foreground` | `#0a0507` | `global.css:84` | Texto sobre primary (`index.astro:548`; `404.astro:11`; `InstallSelector.tsx:114`) |
| `--color-fd-secondary` | `#1a0c10` | `global.css:85` | Sidebar/Fumadocs (`global.css:600`; override `:568`) |
| `--color-fd-secondary-foreground` | `#f4e9ea` | `global.css:86` | Tokens Fumadocs/Tailwind |
| `--color-fd-accent` | `#34141c` | `global.css:87` | Hover de botões (`index.astro:565,661`) e `bg-fd-accent` (`InstallSelector.tsx:41`, `download.astro:33`) |
| `--color-fd-accent-foreground` | `#fff1f2` | `global.css:88` | Tokens Fumadocs/Tailwind |
| `--color-fd-ring` | `#e11d48` | `global.css:89` | Foco (`index.astro:575`) e tokens Fumadocs |
| `--color-fd-overlay` | `rgb(0 0 0 / 0.72)` | `global.css:90` | Overlay Fumadocs |

Overrides da sidebar dark: `--color-fd-muted: #160b0e`, `--color-fd-secondary: #1a0c10`,
`--color-fd-muted-foreground: #a58d92` (`global.css:567-569`); gradiente
`#12080b → #0a0507` (`global.css:570`).

### 3.3 Classes Tailwind usadas pelo site

O site não reescreve os tokens em cada página; usa utilitários Tailwind v4 gerados a partir de
`--color-fd-*`: `text-fd-foreground`, `text-fd-muted-foreground`, `text-fd-primary`,
`text-fd-primary-foreground`, `border-fd-border`, `border-fd-primary`, `bg-fd-card`,
`bg-fd-background`, `bg-fd-primary`, `bg-fd-accent`, `bg-fd-muted/40`, além de
`hover:text-fd-foreground`, `hover:bg-fd-accent`, `text-fd-primary-foreground`.
Exemplos por arquivo: `website/src/pages/index.astro:85,91,110,113,116,159,165,169,184,298,312,326`,
`website/src/pages/download.astro:9,11,16,27,33`, `website/src/pages/404.astro:8-11`,
`website/src/pages/changelog.astro:12-19`, `website/src/layouts/Layout.astro:36`,
`website/src/components/InstallSelector.tsx:27,41,52,68,90,114,120`,
`website/src/components/docs.tsx:61,86,92`.

### 3.4 Fontes

- `Space Grotesk` (400–700, arquivo `space-grotesk-latin.woff2`, 22.288 B) via
  `@font-face` em `global.css:5-14`; variável `--zd-font-sans` (`global.css:32-34`), alias
  `--font-sans` (`:38`), aplicada ao `body` (`global.css:97-100`) e a headings de docs
  (`global.css:289-293`). A landing usa `tracking`/`font-bold` com essa sans.
- `JetBrains Mono` (400–600, arquivo `jetbrains-mono-latin.woff2`, 31.432 B) via
  `@font-face` em `global.css:16-25`; variável `--zd-font-mono` (`global.css:35-37`), alias
  `--font-mono` (`:39`), usada em `code/kbd/pre/samp` (`global.css:118-123`), código de docs
  (`global.css:436-441`), terminal e números de passo da landing (`index.astro:630,741`).
- Ambas são self-hosted, sem chamada de rede/Google Fonts; licenças OFL versionadas em
  `website/src/assets/fonts/licenses/`.

### 3.5 Cores que vivem só dentro dos SVGs (fora do CSS)

Essas cores não mudam quando os tokens de `global.css` mudam; precisam ser trocadas no SVG ou
no gerador. Mesmo quando o hex coincide com um token CSS, é uma cópia literal:

| Arquivo | Linhas | Hex / opacidade | Observação |
|---|---|---|---|
| `docs/assets/logo.svg` | `:5-7` | `#fb7185`, `#e11d48`, `#7f1d32` (gradiente `zd-logo-blood`) | `#7f1d32` não aparece em `global.css`; `#fb7185`/`#e11d48` coincidem com tokens dark |
| `docs/assets/logo.svg` | `:12-16` | `#fff`, `#000`, `#12080b` | `#fff`/`#000` são a máscara; `#12080b` é stroke e coincide com `--color-fd-popover`/card dark |
| `docs/assets/logo.svg` | `:17` | `#fff1f2` | Traço claro; coincide com `--color-fd-primary-foreground` light |
| `docs/assets/banner-dark.svg` | `:5-7` | `#fb7185`, `#e11d48`, `#7f1d32` | Gradiente do logo inline |
| `docs/assets/banner-dark.svg` | `:10-11,14-16,19-21,24-26` | `#ff4d6d`, `#fb7185`, `#e11d48`, `#9f1239` | `#ff4d6d` não existe em `global.css`; glow/linha usam `#e11d48` e `#9f1239` |
| `docs/assets/banner-dark.svg` | `:29,32,34` | `#0a0507`, `#2a1418`, `#e11d48` | Fundo/borda/elipse; coincidem com background/border dark e accent |
| `docs/assets/banner-dark.svg` | `:37-42` | `#fff`, `#000`, `#12080b`, `#fff1f2` | Máscara e marca inline: `#12080b` stroke; `#fff1f2` traço |
| `docs/assets/banner-dark.svg` | `:44-45,53-54` | `#f4e9ea`, `#a58d92` | Texto em paths: foreground/muted-foreground dark |
| `docs/assets/banner-light.svg` | `:5-7` | `#f43f5e`, `#be123c`, `#7f1d32` | `#f43f5e` é primary dark, mas aqui é gradiente light; `#be123c` não está nos tokens CSS ativos (só `--zd-accent-hover` light) |
| `docs/assets/banner-light.svg` | `:10-11,14-16,19-21,24-26` | `#9f1239`, `#be123c`, `#e11d48` | `#9f1239` coincide com accent/primary light; `#e11d48` com dark accent |
| `docs/assets/banner-light.svg` | `:29,32,34` | `#fdf7f7`, `#e7d3d6`, `#e11d48` | Fundo/borda light; `#fdf7f7`/`#e7d3d6` coincidem com tokens light |
| `docs/assets/banner-light.svg` | `:37-42` | `#fff`, `#000`, `#1a0c0e`, `#fff1f2` | `#1a0c0e` stroke/foreground light; `#fff1f2` traço |
| `docs/assets/banner-light.svg` | `:44-45,53-54` | `#1a0c0e`, `#6b4f54` | Texto em paths; coincidem com foreground/muted-foreground light |
| `docs/assets/badge-blood.svg` | `:4-7` | `#9f1239`, `#1a0a0d`, `#fff1f2` | `#1a0a0d` não existe em `global.css`; `#9f1239`/`#fff1f2` coincidem com tokens light |

Valores únicos fora do CSS que precisam de decisão explícita no novo desenho: `#7f1d32`,
`#ff4d6d`, `#1a0a0d`, além dos literais de máscara `#fff`/`#000` e das reproduções de tokens
acima. O TUI tem paleta própria em ANSI fora do site (`packages/terminal/theme.blood:63,66`:
`255;90;31` e `248;81;73`, coberta por `packages/terminal/render_tests.blood:96-105`); não é
afetada pelos tokens do site.

## 4. Duplicação da geometria

A marca do ZeroDeck está copiada inline, não referenciada, nos dois banners:

- Logo: gradiente em `docs/assets/logo.svg:4-8` e grupo `<g transform="translate(0 0) scale(1)">`
  em `:10-18`, com `<mask id="zd-logo-gap">`, `<rect>` do tile, segundo `<rect>` da boca e
  `<line>` do traço (`:11-17`).
- Banner dark: redefinição do gradiente `id="zd-dark-logo"` em
  `docs/assets/banner-dark.svg:4-8` e grupo `<g transform="translate(148 44) scale(1)">` em
  `:35-43`, com a mesma `<mask id="zd-dark-gap">` (`:36-39`), os dois `<rect>` (`:40-41`) e a
  `<line>` (`:42`). As coordenadas (`x1/y1/x2/y2`, `x/y/width/height/rx`, `stroke-width`) são
  as mesmas do logo; mudam apenas o `transform`, os IDs e algumas cores de stroke.
- Banner light: idem em `docs/assets/banner-light.svg:4-8` e `:35-43`
  (`<mask id="zd-light-gap">`, `translate(148 44) scale(1)`).

Bytes exatos da duplicação:

| Componente | Dark | Light |
|---|---:|---:|
| Linhas da máscara + 2 `<rect>` + `<line>` (`:36-42`) | 563 B | 566 B |
| Gradiente + `<g>`/`</g>` (`:4-8` e `:35-43`, sem os paths de texto) | 845 B | 849 B |
| Total dos dois banners | | **1.694 B** de marca duplicada |

O restante (~30 KB por banner) são os `<path>` de texto outlined (`:44-54`). A duplicação não é
detectada por nenhum teste: os testes de assets usam arquivos sintéticos (`<svg>logo</svg>`,
`<svg/>`) e não leem os SVGs reais (ver seção 7); `check-dist` só verifica se URLs relativas
resolvem no `dist`.

O que precisa mudar para o banner deixar de duplicar a marca:

- **Opção recomendada:** um gerador (por exemplo `tools/gen-brand-assets.sh` no estilo de
  `tools/gen-version.sh`, ou script Node em `website/scripts/`) que leia o único `<path>` de
  `docs/assets/logo.svg` e gere `banner-dark.svg`/`banner-light.svg` a partir do mesmo template,
  aplicando o `translate`/escala, as cores do tema e o canto chanfrado, e gerando também o badge
  a partir de `workspace.blood`. Incluir modo `--check` que falha se os arquivos versionados
  divergirem do gerado (e rodar no CI/`just deny`/`lint-infra`, porque não existe hoje nenhum
  teste que compare bytes de assets).
- **`<use>`/sprite:** não é ideal aqui. Os SVGs são consumidos como imagem externa em `<img>`
  (`README.md:4-6`, `index.astro:87`, `docs.tsx:132`) e como favicon (`Layout.astro:24`); um
  `<use href="logo.svg#...">` externo não é carregado de forma confiável nesses contextos e o
  GitHub sanitiza SVGs. Um `<symbol>` interno em cada banner continuaria duplicando a marca nos
  dois arquivos. Se o banner fosse embutido inline no HTML, `<use>` seria possível, mas não é o
  caso do README nem do `og:image`.
- O `og:image` em `Layout.astro:14` aponta sempre para `banner-dark.svg`; o banner novo precisa
  continuar legível como preview social mesmo fora do tema dark.

## 5. Badge `blood`

- `docs/assets/badge-blood.svg` é um SVG estático de 98×20, sem gerador: `0.0.22` aparece em
  `aria-label` (`:1`), `<title>` (`:2`) e `<text>` (`:9`); as cores são literais (`:4-7`).
- Único ponto de uso no repositório: `README.md:16`, linkando para `workspace.blood`. A cópia
  genérica de `sync-docs.mjs:139-155` também o publica em `/zerodeck/docs/assets/badge-blood.svg`,
  mas nenhuma página do site o utiliza.
- **Fonte da verdade da versão do Blood:** `workspace.blood:3` (`toolchain: "0.0.22"`). O
  `_toolchain-sync` do `justfile:880-932` lê esse valor e confere `Dockerfile:23` e
  `tools/blood/Dockerfile:36` (`BLOOD_VERSION`), além de bases/ferramentas; `AGENTS.md:37,72-76`
  e `CONTRIBUTING.md:192-195` documentam que esse pino deve andar junto. O `VERSION` do produto
  é outro (`0.1.7`): **não** derive o badge de `VERSION`, e sim de `workspace.blood → toolchain`.
- O badge não é gerado nem conferido por `tools/gen-version.sh` (que só deriva versões de
  `VERSION`; ver `tools/gen-version.sh:1-8`) nem por `tools/check-version.sh:1-6,28-69`; o
  `_toolchain-sync` também não olha o SVG. Ou seja, um bump de `toolchain` deixa o badge
  desatualizado silenciosamente. Além dele, `website/src/pages/index.astro:12` também crava
  `'Blood 0.0.22'` na lista `facts`, e `README.md:164-186` e `docs/README.md:23,64` têm
  referências textuais ao `0.0.22` (documentação/histórico); ao gerar o badge, vale derivar ou
  atualizar o fact da landing junto para não divergir.
- Na nova geração, o template deve emitir `aria-label="blood <toolchain>"`,
  `<title>blood <toolchain></title>` e o texto visível `<toolchain>` a partir de
  `workspace.blood:3`, preservando o link `README.md:16`. Um `--check` deve comparar o SVG
  gerado com `docs/assets/badge-blood.svg` para falhar em bumps esquecidos.

## 6. Documentos que descrevem a identidade

| Arquivo / região | O que diz sobre marca, tema, logo ou cores |
|---|---|
| `README.md:1-21` | Banner `<picture>` com `banner-dark.svg`/`banner-light.svg`, alt com o slogan "ZeroDeck — Native. Fast. Built in Blood. The next-generation plugin loader for Steam Deck.", tagline "A native, Blood-powered plugin loader for Steam Deck." e badge `blood` local linkando para `workspace.blood`; os demais badges são shields.io |
| `README.md:30-50,164-186` | Copy de posicionamento ("Native core", "Decky compatibility", "Hardened by default", "MIT, clean-room") e instruções de desenvolvimento que citam `Blood 0.0.22` e a imagem `zerodeck-blood-dev:0.0.22` |
| `docs/README.md:1-12` | Cabeçalho centralizado com `<img src="assets/logo.svg" width="88">` e título "ZeroDeck documentation"; é a página de overview dos docs |
| `AGENTS.md:5` ("Project Identity & Hard Legal Boundary") | "Identity" aqui é identidade jurídica/limite GPL, não visual; em `AGENTS.md:37,72-76` fixa Blood `0.0.22`, `toolchain` em `workspace.blood` e que versões duplicadas devem andar juntas (sem regra para badge/logo) |
| `CONTRIBUTING.md:191-195` | Regra de bump do Blood: alterar `toolchain` em `workspace.blood` e `BLOOD_VERSION`/SHA em `tools/blood/Dockerfile` junto |
| `CONTRIBUTING.md:224-233` | Documenta o site Astro/Fumadocs, `sync-docs.mjs`, `meta.json` de navegação e allowlist de ícones da sidebar (`website/src/lib/source.ts`); não há guia de logo/banner/badge |
| `docs/migration/docs-audit.md:12` | Registra que o README tem "Blood banner/tagline/badge" e que a documentação foi migrada; é auditoria histórica, não decisão de design |
| `CHANGELOG.md` | Histórico gerado pelo release train; não é editado manualmente (AGENTS §5) |
| `website/content/*` | **Não existe**; o conteúdo do site é gerado a partir de `docs/` e documentos da raiz pela allowlist de `website/scripts/sync-docs.mjs:8-18`, consumido por `website/src/lib/source.ts:52-58`. As páginas vivem em `website/src/pages/` e os estilos em `website/src/styles/global.css` |
| `notes/*` | Nenhum dos arquivos atuais em `notes/` (`blood-*`, `chip-review-*`, `deep-review-*`, `validation-*`, `wave*-review-response.md`) contém decisão de marca, tema, logo, banner ou cores; a busca por `brand|visual|logo|banner|theme|color` só encontra assuntos de runtime/review. Não há `notes/visual-identity*` no histórico acessível do git |

### Decisões anteriores recuperadas do histórico

A task antiga de "visual identity" não está como nota em `notes/`; ela aparece no histórico de
commits:

- `ed7b20f` (`docs(readme): rebrand with Manifesto banner, tile logo, and full-project README`,
  2026-11-24): decidiu o banner "Manifesto" com marca de tile de zero cortado, wordmark
  (Inter) convertido em paths, variantes dark/light, `docs/assets/logo.svg` para avatar/social
  preview e um design spec/implementation plan; removeu claims não comprovados e badge de
  release até existir release.
- `5fab2d5` (`docs: overhaul documentation site UI and navigation (#116)`, corpo com
  `feat(website): add branded docs visual identity` e `feat(website): redesign landing page
  with quick start and feature grid`): decidiu a identidade visual do site Astro+Fumadocs —
  fontes locais OFL Space Grotesk e JetBrains Mono, landing com quick start/terminal/comando de
  instalação copiável/grade de features, `meta.json` para sidebar, logo do overview renderizado
  em `docs.tsx` porque HTML cru é descartado no pipeline Markdown, fallback de cópia, link
  Download sempre alcançável, item ativo único do docs root, e testes de responsividade
  (320 px sem overflow) e tema.
- `008daaa` (`docs(blood): dark blood theme for the website, banner and badges`, merge
  `3012b5e`): decidiu o tema "dark blood" — paleta rosa/carmesim nos tokens de `global.css`,
  banner dark/light e badge `blood` local gerado em 98×20 substituindo o badge shields.io
  `blood-0.0.22-111111`; atualizou `logo.svg`, banner e páginas 404/download/index. É a origem
  do badge estático com `0.0.22` cravado.

**O que preservar no conceito novo:** o par de banners dark/light controlado por
`prefers-color-scheme` no README (`README.md:4-6`); o `og:image` absoluto via `Astro.site`
(`Layout.astro:14,29`); o diretório canônico `docs/assets/` com cópia automática para o site e
reescrita de links (`sync-docs.mjs`, `remark-links.ts`); fontes self-hosted com licenças OFL;
logo acessível (`role="img"`, `aria-label`, `<title>` em todos os SVGs; `alt` vazio quando
decorativo em `index.astro:87` e `docs.tsx:135`); renderização do logo do overview em
`docs.tsx:128-136`; tema claro/escuro, toggle testado e layout sem overflow em 320 px
(`site.spec.ts:47-54,166-174`); a narrativa "Native. Fast. Built in Blood." e a separação
MIT/clean-room, salvo decisão editorial explícita em contrário.

## 7. Testes e CI que tocam nos assets

| Mecanismo | O que cobre | Limites / o que não cobre |
|---|---|---|
| `website/tests/sync-docs.test.ts:46,104` | Fixture cria `docs/assets/logo.svg` e verifica cópia para `website/public/docs/assets/logo.svg` | Usa SVG sintético `<svg>logo</svg>`; não lê o logo real nem valida conteúdo/dimensões |
| `website/tests/sync-docs.test.ts:118-152` | HTML centralizado com `<img src="assets/logo.svg">` mantém wrapper e remove H1 | Fixture sintética; não valida SVG |
| `website/tests/sync-docs.test.ts:154-209` | Create/edit/remove/rename de docs e assets: reescreve `logo.svg`, remove e confirma limpeza de `public/docs/assets` (`:177-183,203-208`) | Nomes são exemplos de fixture; não protege os caminhos reais nem o conteúdo do logo |
| `website/tests/remark-links.test.ts:21,54,113-122` | Rewrite de `assets/logo.svg` para `/zerodeck/docs/assets/logo.svg` em imagem, HTML cru e links de docs | Fixture `<svg/>`; só garante o prefixo `docs/assets` |
| `website/tests/dist.test.ts:19-22` + `website/scripts/check-dist.mjs:123-189` | Lê o `website/dist` real e falha se `href`/`src` internos não resolverem (inclui `<link rel="icon" href>` e `<img src>` do logo) | `attributesOf` só captura `href`/`src` (`check-dist.mjs:90-98`), **não** captura `content` de `<meta property="og:image">`; não valida `alt`, nem bytes dos SVGs |
| `website/tests/site.spec.ts:3-54` | Landing carrega, textos/headings, comando de cópia, overflow 320 px | Não verifica se `logo.svg` foi carregado nem seu conteúdo; não testa banner/`og:image` |
| `website/tests/site.spec.ts:166-173` | Toggle de tema altera `class` do `<html>` | Não valida contraste/cores, apenas troca de classe |
| `website/tests/install.test.ts:1-16` | Comandos de instalação | Sem relação com assets |
| `website/tests/serve-dist.mjs:12` | Servidor de teste serve `.svg` como `image/svg+xml` | Não compara arquivos |
| `apps/release/release_d1_tests.blood:166-175` + `apps/release/docs_links.blood:704-779` | Testes de `docs-links`; o fixture usa `assets/logo.svg` sintético | Não usa os assets reais; cobre links/âncoras |
| `just docs-links` (`justfile:197-200,832-834`; `apps/release/docs_links.blood:259-305,704-779`) | Checa Markdown do repo (README/docs/guides etc.) e HTML `href`/`src`/`srcset`; pegaria `docs/assets/banner-*.svg` e `badge-blood.svg` quebrados no README e `assets/logo.svg` em `docs/README.md` | Só o primeiro candidato de `srcset` (`docs_links.blood:297-305`); não olha `og:image` do site (não é Markdown) nem conteúdo de SVG |
| CI `website` (`.github/workflows/ci.yml:127-139`) | `ZERODECK_NATIVE=1 just check-website` (lint, check, build, unit + Playwright) | Nenhum teste compara bytes/estrutura de logo/banner/badge com um gerador/versão do toolchain |
| CI `deny` (`.github/workflows/ci.yml:59-69`; `justfile:866-871`) | `check-graph`, `check-license`, `check-version` | `check-version.sh` cobre `VERSION`/Blood/ Python/frontend, não badge, não `workspace.blood` toolchain contra assets |
| CI `docker` lint-infra (`.github/workflows/ci.yml:165-168`) | `just lint-infra` → `_toolchain-sync` (`justfile:880-932`) | Confere toolchain/docker pins, não `badge-blood.svg` nem SVG de marca |
| CI `pages` (`.github/workflows/pages.yml:16-34,50-61`) | `check-website`, upload de `website/dist`, smoke de rotas + um JS | Smoke não busca imagens/`og:image`; `website/dist` não é versionado |

**O que quebra se um arquivo for renomeado:**

- `docs/assets/logo.svg` → se renomeado, é preciso atualizar `docs/README.md:3`,
  `website/src/layouts/Layout.astro:24`, `website/src/pages/index.astro:87` e
  `website/src/components/docs.tsx:132` (além de qualquer novo uso). `sync-docs` copia o novo
  nome automaticamente (`sync-docs.mjs:141-155`) e `remark-links.ts:122-127` reescreve
  `assets/<novo>` para `/zerodeck/docs/assets/<novo>`; os fixtures de teste continuam usando
  `logo.svg` sintético e não quebram. O `dist.test` pega `favicon`/`img` quebrados no HTML
  exportado, mas os fixtures não impedem um link esquecido em `docs/README.md` fora do site; o
  `docs-links` pega referências Markdown quebradas. Se sair de `docs/assets/`, quebram o
  `sync-docs` (`:84-85,139-155`) e a regra de rewrite (`remark-links.ts:122-127`), e o site deixa
  de servir o arquivo.
- `banner-dark.svg`/`banner-light.svg` → atualizar `README.md:4-6` e `Layout.astro:14` (dark).
  `just docs-links` deve pegar `srcset`/`src` quebrados no README; **`check-dist` e o smoke de
  Pages não checam `og:image`**, então `Layout.astro:14` pode apontar para arquivo inexistente
  sem falha de teste conhecida. O README precisa manter os dois `source` e o fallback dark.
- `badge-blood.svg` → atualizar `README.md:16`; `just docs-links` pegaria o link quebrado no
  README. Nenhum teste valida a versão interna `0.0.22`.
- `docs/assets` como diretório → `sync-docs.mjs:85,139-155`, `remark-links.ts:122-127`, os
  hardcodes `/docs/assets/...` em `Layout.astro:14,24`, `index.astro:87`, `docs.tsx:132` e os
  testes de fixture precisam mudar; não é uma renomeação barata.

## 8. Plano de migração em um PR

Premissas: novo `logo.svg` 152×152 com um único `<path>` (sem `<linearGradient>`, sem `<mask>`);
banners dark/light regenerados com a marca nova e canto chanfrado; `badge-blood.svg` gerado a
partir de `workspace.blood:3` (`toolchain`), não de `VERSION` nem editado à mão.

### 8.1 Arquivos a criar / alterar / remover

| Ação | Arquivo | Mudança |
|---|---|---|
| Criar | `tools/gen-brand-assets.sh` (ou script equivalente) | Gerador determinístico (padrão `tools/gen-version.sh`, com Python embutido, ou Node em `website/scripts/`) que lê `workspace.blood:3` e o `<path>` único de `docs/assets/logo.svg` e emite `banner-dark.svg`, `banner-light.svg` e `badge-blood.svg`; suporta `--check` e `--write`; falha se o logo tiver mais de um path, `mask`/`linearGradient` ou viewBox diferente de `152 152`. |
| Criar | `website/tests/brand-assets.test.ts` e/ou `tools/test-gen-brand-assets.py` | Testes de invariantes: logo com um `<path>` e viewBox 152; banners contêm/derivam do `d` do logo e não têm cópia divergente; badge contém exatamente o `toolchain` de `workspace.blood:3`; `--check` falha em drift. Se for teste Node, adicionar o arquivo à lista explícita de `website/package.json:13` (o `node --test` não descobre arquivos fora da lista). |
| Alterar | `docs/assets/logo.svg` | Substituir pelo SVG 152×152 de um `<path>` único; manter `role="img"`, `aria-label="ZeroDeck logo"` e `<title>ZeroDeck</title>` (`docs/assets/logo.svg:1-2`). Definir `fill` explícito (não usar `currentColor`: é consumido por `<img>`/favicon, onde não herda cor do documento); validar contraste em light/dark e leitura em 16–32 px (favicon `Layout.astro:24`, header 32 px `index.astro:87`, docs 56/88 px `docs.tsx:133-134`, `docs/README.md:3`). Se o ícone óptico ≤20 px virar arquivo separado, criá-lo em `docs/assets/` e apontar o favicon/uso pequeno para ele, mantendo `logo.svg` como marca principal. |
| Alterar | `docs/assets/banner-dark.svg`, `docs/assets/banner-light.svg` | Regenerar via gerador com a marca nova e o canto chanfrado; manter `viewBox="0 0 880 240"`, `width="880"`, `height="240"`, `role="img"`, `<title>` e `aria-label` em sincronia com o alt do README (`README.md:6` e os `<title>` atuais em `banner-*.svg:1-2`). Remover gradiente/máscara do logo dentro do banner; o fundo pode conservar os tokens do tema, mas as cores da marca devem vir do template/gerador, não de cópias manuais. Preservar os dois arquivos: `banner-dark.svg` é o `og:image` (`Layout.astro:14,29`). |
| Alterar | `docs/assets/badge-blood.svg` | Passar a ser saída do gerador (não editar à mão): `aria-label`, `<title>` e `<text>` com `workspace.blood:3`; manter 98×20 e atualizar as cores se a paleta nova mudar. |
| Alterar | `workspace.blood`? não; `tools/check-version.sh` / `justfile` | Não alterar `workspace.blood`; conectar `tools/gen-brand-assets.sh --check` ao gate de versões (por exemplo em `tools/check-version.sh` perto de `:28-31`, chamado por `just deny`/`check-version`, e/ou em `just _toolchain-sync` `justfile:878-932`). Assim um bump de `toolchain` exige regenerar o badge. |
| Alterar (fora do óbvio) | `website/src/pages/index.astro:12` | O array `facts` crava `'Blood 0.0.22'`; derivar do mesmo gerador/import gerado ou atualizar junto para não divergir do badge. |
| Alterar (condicional a rename/ícone) | `website/src/layouts/Layout.astro:14,24`, `website/src/pages/index.astro:87`, `website/src/components/docs.tsx:128-136`, `docs/README.md:3`, `README.md:4-6,16` | Só mudam se o nome do arquivo ou o tamanho/alt mudar; manter `og:image` sempre apontando para a variante dark, o favicon para o logo (ou ícone óptico) e os dois `<source>` do README. Não apagar o `og:image` nem trocar por URL relativa. |
| Alterar (recomendado) | `website/scripts/check-dist.mjs:90-98` e `website/tests/dist.test.ts` | `attributesOf` só lê `href`/`src`; adicionar verificação de `meta[property="og:image"]` (`content`) ou um teste em `dist.test.ts` que extraia a URL do `og:image` e confirme o arquivo em `website/dist` e a dimensão/`viewBox`. Hoje um `banner-dark.svg` ausente/renomeado não é pego pelo `check-dist`. |
| Alterar (recomendado) | `website/src/styles/global.css` | Se a nova identidade mudar a paleta, atualizar os tokens `:root` (`:27-63`), `.dark` (`:65-91`) e overrides de sidebar (`:512-519,565-571`); o gerador deve ler a mesma paleta (ou um JSON/fonte única) para não voltar a criar literais divergentes. |
| Alterar (docs) | `README.md` / `CONTRIBUTING.md:224-233` / `AGENTS.md:76` | Se o texto/alt do banner ou tamanho do logo mudar, atualizar README e `docs/README.md`; documentar em CONTRIBUTING/AGENTS que `docs/assets` é gerado e que `tools/gen-brand-assets.sh --check` é obrigatório após bump de `toolchain`. Não editar `VERSION`, `package.blood`, `frontend/package.json`, `hosts/python/pyproject.toml` nem `CHANGELOG.md` manualmente (regras de release/AGENTS). |
| Remover | — | Nenhum arquivo versionado precisa ser removido além da geometria duplicada que some ao regenerar os banners. **Não** commitar `website/public/docs/assets/`, `website/.generated/`, `website/dist/`, `website/test-results/` ou `website/playwright-report/` (todos ignorados em `.gitignore:35-40`). Não criar sprite externo com `<use>` externo (não funciona nos contextos `<img>`/GitHub/favicon). |

### 8.2 Ordem dos commits (um PR, commits pequenos e verificáveis)

1. **`test(brand): lock brand asset invariants`**
   - Adicionar os testes de invariantes (logo de um path, banner derivado do logo, badge igual
     ao `toolchain`) e incluí-los na lista de `website/package.json:13` ou no runner de `tools`.
   - Idealmente os testes de estrutura do logo/badge falham antes da migração; se o PR precisar
     de cada commit verde, juntar este commit com o passo 2 (ver nota abaixo).
2. **`feat(brand): generate logo, banners and badge from a single source`**
   - Adicionar `tools/gen-brand-assets.sh` com `--write`/`--check`.
   - Substituir `logo.svg` pelo path único 152×152, regenerar `banner-dark.svg` e
     `banner-light.svg` (marca + canto chanfrado) e gerar `badge-blood.svg` a partir de
     `workspace.blood:3`.
   - Derivar/ajustar `website/src/pages/index.astro:12`; ligar `--check` a
     `tools/check-version.sh`/`just _toolchain-sync`; atualizar `website/package.json` se houver
     novo teste de website.
   - Se o ícone óptico ≤20 px for arquivo separado, incluí-lo aqui e atualizar
     `Layout.astro:24`/`index.astro:87` (ou deixar claro que o favicon usa a marca principal).
3. **`test(website): guard og:image and brand asset resolution`**
   - Estender `website/scripts/check-dist.mjs`/`website/tests/dist.test.ts` para validar o
     `content` de `og:image` e, se útil, um teste Playwright que confirme `200`/`image/svg+xml`
     para `logo.svg` (favicon/header) e `banner-dark.svg` via `serve-dist.mjs`.
   - Este commit pode ser combinado com o 2 se o time preferir um PR de um único commit; o
     importante é que o gate cubra o ponto cego do `og:image`.
4. **`docs(brand): document generated assets and update references`**
   - Atualizar `README.md`/`docs/README.md` se alt, tamanho ou nomes mudarem; atualizar
     `CONTRIBUTING.md:224-233` e `AGENTS.md:76` para a regra de geração/checagem; manter
     `notes/brand-surface.md` como mapa de auditoria (ou referenciá-lo se o time quiser).

### 8.3 Verificação em Docker por passo

Use `just` (que usa Docker por padrão) ou o comando direto equivalente. Para regenerar:

```bash
# passo 2: escrever os SVGs gerados + cópia do site
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc './tools/gen-brand-assets.sh --write'
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc 'pnpm --dir website exec node scripts/sync-docs.mjs'

# construir o site completo (sync-docs + astro build)
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc 'pnpm --dir website build'
```

Conferir drift do gerador, links e site:

```bash
# passo 1/2/3: o gerador não pode divergir dos arquivos versionados
docker compose --profile dev run --rm --no-deps -T dev \
  sh -lc './tools/gen-brand-assets.sh --check'

# website: lint + tsc + build + node tests + Playwright (roda no container dev)
just check-website

# links relativos e âncoras de README/docs (inclui imagens e banners do README)
just docs-links

# gate de versões/badge/toolchain
just deny
# ou apenas o check de versões: just check-release-versions
```

Equivalentes diretos quando as dependências do site já estão instaladas no volume:

```bash
docker compose --profile dev run --rm --no-deps -T dev sh -lc \
  'pnpm --dir website lint && pnpm --dir website check && pnpm --dir website build && pnpm --dir website test'
```

Se o PR tocar `justfile`, `Dockerfile`, `compose.yaml`, `.devcontainer/` ou `.github/**`, rodar
também `just lint-infra` e `just ci` (regra de `AGENTS.md` §6-7). Antes de fechar, rodar ainda
`./tools/check-graph.sh`, `./tools/check-version.sh`, `blood check` e
`blood test --engine native packages/runtime/ws_session` (ou o `just check` completo, que inclui
Blood, Python, frontend, website e release scripts — `justfile:681`).

### 8.4 Riscos principais da migração

1. **Banner continuar duplicando a marca e divergir do logo.** Hoje há 1.694 B de geometria
   copiada nos dois banners e nenhum teste compara bytes; regenerar só o logo deixaria os
   banners com o desenho antigo (e `og:image`/README contradizendo a marca). Mitigação:
   gerador de fonte única + `--check` obrigatório + regenerar os dois banners e confirmar o
   `d` do path embutido.
2. **Referências fora do óbvio quebram silenciosamente.** O favicon (`Layout.astro:24`), o
   `og:image` (`Layout.astro:14`, que o `check-dist` não lê porque só captura `href`/`src`), o
   logo do overview em `docs.tsx:128-136` (o README Markdown é descartado no site), a cópia do
   `docs/README.md:3`, o `sync-docs`/`remark-links` com `docs/assets` hardcoded e o `srcset` do
   README são pontos distintos. Mitigação: manter os nomes de arquivo estáveis, atualizar todos
   os pontos mapeados na seção 1, estender `check-dist` para `og:image` e rodar `just docs-links`.
3. **Badge e versão do toolchain divergirem (ou usar `VERSION` errado).** `badge-blood.svg`
   crava `0.0.22` em três lugares e o fact da landing também; `workspace.blood:3` é a fonte da
   verdade do Blood, enquanto `VERSION` (`0.1.7`) é a versão do ZeroDeck. Um bump de `toolchain`
   não é detectado por `check-version.sh`/`_toolchain-sync` hoje. Mitigação: gerar o badge de
   `workspace.blood:3`, ligar `--check` em `just deny`/`lint-infra` (ou `tools/check-version.sh`)
   e derivar/atualizar `index.astro:12`.
4. **Legibilidade da marca monocromática em escalas pequenas e nos dois temas.** O logo atual
   tem gradiente próprio; o novo `<path>` único com `fill` fixo não adapta a tema via
   `currentColor` quando carregado como `<img>`/favicon, e é usado de 16–32 px (favicon/header)
   a 56–88 px (docs). Validar a forma no tamanho pequeno e, se necessário, usar o ícone óptico
   ≤20 px como arquivo próprio referenciado em `Layout.astro:24`/`index.astro:87`, mantendo o
   contraste nos dois temas; ajustar alt/título acessíveis se o texto mudar.
