# Briefing de identidade: o que "Blood" significa neste projeto

Auditoria read-only (base `main` em `8f4e06b`). Complementa `notes/brand-surface.md` sem repetir o inventário de
assets: aqui ficam sentido, tom, paleta e metáforas disponíveis.

## 1. Como a linguagem Blood é descrita

- **Produto e promessa:** "A native, Blood-powered plugin loader for Steam Deck" que "Runs Decky plugins on a
  smaller, faster, security-first core" (`README.md:11-12`); "One Blood daemon built on `std` and `pkg/http`; no
  bundled interpreter in the core" (`README.md:32`).
- **Linguagem que decide, biblioteca que transporta:** Blood define "what a function may do (`needs { … }`,
  `fails { … }`), what a package may do (`caps: […]`), and what a test can prove (`provide { … }`, `pkg/verify`)"
  (`docs/architecture/adr/0023-blood-migration-in-one-pull-request.md:11-15`); "**Blood owns decisions; `std.sys`
  and `pkg/*` do transport.**" (`:36-37`).
- **Segurança e fail-closed:** "Hardened by default" com path jails, escritas atômicas, downloads verificados,
  updates assinados, privilege drop e workers supervisionados (`README.md:35-36`); "Never weaken or bypass these
  invariants" (`AGENTS.md:47`), com SHA-256, licenças e capacidades fail-closed (`AGENTS.md:50`, `:75`;
  `SECURITY.md:47-53`). O ADR 0024 registra que o modelo Blood é "fail-closed and cannot widen privileges"
  (`docs/architecture/adr/0024-blood-lifecycle-strict-administration.md:29-31`).
- **Tamanho e desempenho:** "Fast and small. Millisecond startup, single-digit MiB idle memory and a compact
  release binary" (`README.md:37`); baseline de **9.5 MiB**, **62 ms p95** e **9.4 MiB RSS** (`README.md:149-153`),
  orçamentos de ≤150 ms e ≤16 MiB (`docs/architecture/performance-budget.md:24-27`). A medição de origem valoriza
  "855.928 B, 2,75 MiB RSS, p95 1,31 ms" e um reactor de uma thread (`docs/migration/zerodeck-blood-analysis.md:24-26`).
- **Pureza, caps e FFI mínima:** domínio puro declara `caps: []` e nenhum `needs`; só adaptadores tocam
  Fs/Net/Process/Clock (`CONTRIBUTING.md:27-30`; `AGENTS.md:38-39`); FFI fica em adaptadores pequenos com símbolos
  explícitos (`AGENTS.md:39`). "O ganho não vem da troca de linguagem" — vem de efeitos declarados, capacidades
  verificadas e provas (`docs/migration/zerodeck-blood-analysis.md:18`).
- **Minimalismo e prova:** "Keep only words that inform: omit `;`, `let mut`..." (`docs/migration/blood-idioms.md:115`);
  ownership visível no call site (`:116`); docs explicam "contract/invariant/range/order/ownership, not restate
  names" (`:118`); traps encerram o processo e pulam cleanup (`:124-128`); "Prove the invariants instead of describing
  them" (`ADR 0023:52`).
- **Tom de voz:** técnico, seco, imperativo e adversarial na defesa. Em inglês: frases curtas,
  "NEVER/MUST/Do not/Keep/Prefer", voz ativa, números e comandos no lugar de adjetivos (`AGENTS.md:7-9`,
  `CONTRIBUTING.md:21-30`, `README.md:30-45`); em pt-BR (análise/notas): evidência na mão, "condição dura", "o risco
  é alto e o retorno é zero" (`docs/migration/zerodeck-blood-analysis.md:16-18`). Adjetivos recorrentes: **native,
  small/compact, fast, hardened, fail-closed, clean-room, pure, explicit, bounded, monotonic, signed, verified,
  deterministic, audited**. Verbos: **owns, refuses/rejects, traps, enforces, pins, proves, drops, verifies, keeps out**.

## 2. Onde "blood" aparece na marca hoje

- **Toolchain e arquivos:** `workspace.blood` é "ZeroDeck Blood workspace" com `toolchain: "0.0.22"`
  (`workspace.blood:1-3`); há 373 arquivos `.blood` e 43 manifests (35 pacotes + 7 apps + 1 tool)
  (`docs/migration/final-report.md:26-28`). Extensões/manifestos (`package.blood`), `theme.blood` e `.Blood` como
  origem de dependência fazem parte da identidade.
- **Badge de versão:** `docs/assets/badge-blood.svg` tem `aria-label`/`<title>` "blood 0.0.22" e texto "blood" +
  "0.0.22" (`:1-2`, `:8-9`), com `#9f1239` à esquerda, `#1a0a0d` à direita e texto `#fff1f2` (`:4-7`). O README o
  liga a `workspace.blood` (`README.md:16`); a landing mostra "Blood 0.0.22" (`website/src/pages/index.astro:12`).
  É versão da linguagem, não do produto (`VERSION`: `0.1.7`; `apps/daemon/package.blood:3`).
- **Tagline e banners:** "Native. Fast. Built in Blood." aparece no `alt` (`README.md:6`) e em
  `aria-label`/`<title>` dos dois SVGs (`docs/assets/banner-dark.svg:1-2`; `docs/assets/banner-light.svg:1-2`),
  sempre com "The next-generation plugin loader for Steam Deck."; "Blood-powered" está em `README.md:11`. Os banners
  têm gradientes `zd-dark-blood`/`zd-light-blood` (`banner-dark.svg:9`; `banner-light.svg:9`) e o logo tem
  `zd-logo-blood` (`docs/assets/logo.svg:4`).
- **Site e UI:** a landing repete "One Blood daemon built on `std` and `pkg/http`" (`website/src/pages/index.astro:18`),
  "Run Decky plugins on a Blood core" (`:62`), "Native Blood plugin loader for Steam Deck" (`:107`) e "native Blood
  core" (`:303`). No `frontend/` não há string de UI com "blood", só o comentário em
  `frontend/src/qam/system/types.ts:6` e os prefixos de console `[ZeroDeck]` (`frontend/src/index.ts:120`).
- **CLI, daemon e logs:** a CLI é `zerodeck`: `zerodeck <version>`, erro `zerodeck: <message>`
  (`apps/cli/render.blood:7-15`) e `zerodeckd: ${err}` (`apps/daemon/main.blood:1077`). Há uma mensagem que cita
  "the Blood CLI" (`apps/cli/exec.blood:426`) e `build_id: "blood"`/`"blood-vertical-slice"` no daemon
  (`apps/daemon/dispatch.blood:470`, `:546`; `apps/daemon/config.blood:6`). Nenhum log prefix usa "blood".
- **Laranja/vermelho visual hoje:** o site é carmim/rosa (`global.css:30-31`, `:68-69`); logo e banner usam gradiente
  vermelho-rosa (`logo.svg:5-7`; `banner-dark.svg:5-7`); no TUI o acento é **laranja** e o vermelho só aparece como
  `Danger` (`packages/terminal/theme.blood:27-29`, `:63-66`). O TUI colore "ZeroDeck" com `.Accent`
  (`packages/terminal/render.blood:265`).

## 3. Metáforas já ocupadas

- **Blood = linguagem/versão/toolchain**, não nome do produto: "clean-room, MIT-licensed Blood replacement"
  (`AGENTS.md:7`), imagem `zerodeck-blood-dev:0.0.22` (`README.md:164`; `AGENTS.md:72`) e badge `blood 0.0.22`
  (`badge-blood.svg:1-2`).
- **"Built in Blood"/"Blood-powered"** é selo de origem e desempenho, ligado a "Native. Fast." (`README.md:6`, `:11`),
  não a violência ou medicina.
- **Símbolos:** o logo atual é quadrado arredondado vermelho com corte/linha diagonal clara (`logo.svg:11-17`), sem
  gota, coração ou veia; busca em docs/assets/ícones não achou gota, coração, veia ou pulso desenhados. "heartbeat" só
  existe como liveness do protocolo CEF (`docs/architecture/wire-protocol.md:166`; `frontend/src/index.ts:219-230`) e
  "drop" é privilégio (`AGENTS.md:51`), não sangue. O badge é puramente tipográfico (`badge-blood.svg:1-10`).
- **Tema do terminal:** `packages/terminal/theme.blood:1` diz espelhar o antigo `theme.rs`; vermelho já é erro
  (`Danger`, `render.blood:695`), enquanto a marca no terminal é laranja (`theme.blood:27-29`, `:63`).
- **Cultura interna:** migração, ADRs 0023/0024, `docs/migration/*`, notas e checklists usam "Blood" como linguagem e
  método (regras, provas, fail-closed); o histórico não deve ser reescrito.

## 4. Paleta real

- **Site claro** (`website/src/styles/global.css:27-63`): acento/primário/anel `#9f1239`, hover `#be123c`; fundo
  `#fdf7f7`, texto `#1a0c0e`; muted `#f8edef`/`#6b4f54`; borda `#e7d3d6`; primário sobre `#fff1f2`; secundário
  `#f6e4e7`/`#3f1118`; acento suave `#fde7e9`/`#6b0f24`; código `#fbf2f3`/`#e7d3d6`; overlay `rgb(26 12 14 / 0.32)`.
- **Site escuro** (`global.css:65-91`): acento `#e11d48`, hover `#fb7185`, primário `#f43f5e` sobre `#0a0507`; fundo
  `#0a0507`, texto `#f4e9ea`; muted `#1a0c10`/`#a58d92`; card/popover `#12080b`; borda `#2a1418`; secundário
  `#1a0c10`/`#f4e9ea`; acento `#34141c`/`#fff1f2`; anel `#e11d48`; código `#0d0608`/`#2a1418`; overlay
  `rgb(0 0 0 / 0.72)`.
- **Logo/banner/badge:** logo `#fb7185 → #e11d48 → #7f1d32` (claro `#f43f5e → #be123c → #7f1d32`)
  (`logo.svg:4-8`; `banner-dark.svg:4-8`; `banner-light.svg:4-8`); linha diagonal `#fff1f2` (`logo.svg:17`) e
  filete/realce `#e11d48` (`banner-dark.svg:23-27`, `:33`); badge `#9f1239` + `#1a0a0d` + `#fff1f2` (`badge-blood.svg:4-7`).
- **TUI** (`packages/terminal/theme.blood:27-29`, `:61-72`): `Accent`/`Title` = RGB `255;90;31` (`#ff5a1f`, laranja);
  `Ok` = `63;185;80` (`#3fb950`, sucesso); `Warn` = `210;153;34` (`#d29922`, alerta); `Danger` = `248;81;73` (`#f85149`,
  falha/destrutivo); `Info` = `88;166;255` (`#58a6ff`, informação); `Preview` = `188;140;255` (`#bc8cff`, preview);
  `Muted` = `139;148;158` (`#8b949e`); `Header` = `255;255;255`; `Border` = `48;54;61` (`#30363d`); `Selection` =
  texto branco sobre `48;54;61`. Sem cor, usa negrito/dim/reverse (`:52-59`). `.Ok/.Warn/.Danger` marcam contagens e
  estados (`render.blood:683-695`; `render_tests.blood:99`).

## 5. Restrições e oportunidades

- **Preservar produto e papel de "Blood":** ZeroDeck é o produto; Blood é a linguagem e o selo "Built in Blood". Não
  transformar "blood" em nome principal nem em versão do app (o badge `blood 0.0.22` é toolchain; `VERSION` é `0.1.7`).
- **Preservar frases e badge:** "Native. Fast. Built in Blood." e "The next-generation plugin loader for Steam Deck."
  estão gravadas nos banners e no README; "Blood 0.0.22" está na landing e no badge. Mudar exige atualizar
  `README.md:6`, `banner-dark.svg:1-2`, `banner-light.svg:1-2` (textos são `<path>` outlines, `:44-54`, não texto
  editável), `badge-blood.svg:1-2,8-9` e `website/src/pages/index.astro:12`.
- **Resolver a tensão cromática:** web/logo são carmim-rosa (`#9f1239`/`#e11d48`), mas o acento de marca do TUI é
  laranja `#ff5a1f` e o vermelho `#f85149` já significa `Danger`. Se a nova marca abraçar vermelho-sangue no terminal,
  separe valor/saturação do vermelho de erro ou mantenha o laranja como assinatura do TUI; testes ancoram o ANSI
  (`render_tests.blood:99`; `docs/architecture/compatibility-matrix.md:104`).
- **Suportar os dois fundos e 16–32 px:** o site tem versões clara/escura (`global.css:27-91`); o badge é minúsculo
  (`98×20`, `badge-blood.svg:1`); o símbolo precisa funcionar monocromático (`NO_COLOR`, `theme.blood:52-59`) e não
  depender de detalhe fino.
- **Referências que citam a marca e podem precisar de ajuste:** `README.md` (banner/tagline/badge e textos),
  `docs/assets/banner-{dark,light}.svg`, `docs/assets/badge-blood.svg`, `website/src/pages/index.astro` (copy/fatos),
  `website/src/layouts/Layout.astro:14,24` (favicon/`og:image`), `website/src/components/docs.tsx:131-136` (logo dos
  docs), `docs/README.md:3`, `packages/terminal/theme.blood`, `apps/daemon/{config,dispatch}.blood` (`build_id`),
  `apps/cli/exec.blood:426`, `tools/blood/Dockerfile:3`, `tools/blood/README.md:3`, `zerodeck-blood-dev:0.0.22` em
  `README.md:164`, `justfile:30` e `.github/workflows/ci.yml:55`, `.github/ISSUE_TEMPLATE/01_bug_report.yml:79-80`,
  `docs/guides/developer-quickstart.md:8,72`, `deploy/update/ARCHIVE-README.md.in:11`, `deploy/update/README.md:3`,
  `deploy/update/RELEASE.md:15` e `SECURITY.md:27,53`. `docs/migration/*` são histórico e não pedem reescrita.
- **Evitar contradizer o tom:** a marca deve parecer "hardened, small, fast, clean-room", não gore/violência nem
  promessa médica. O vermelho já é forte; use-o com contenção e deixe o "sangue" ser estrutura (célula, vaso, tipagem),
  não líquido decorativo.

## 6. Três leituras possíveis de "sangue" para uma marca de software

1. **Hemácia (disco bicôncavo) — o núcleo pequeno e autossuficiente.** Visual: disco/anel vermelho com concavidade
   central, opcionalmente um corte diagonal que ecoa o logo atual (`logo.svg:13-17`); o "0" de ZeroDeck vira a célula.
   Prós: geométrico, abstrato, funciona em uma cor, liga-se a "small core / std / caps: []" (`README.md:32`,
   `AGENTS.md:38`). Contras: a 16 px a concavidade some e vira donut, alvo ou botão de gravar; exige aro grosso ou
   assimetria para ler. Clichê: médio-baixo (hemácia é menos batida que gota).
2. **Veia/filamento (vaso com um nó) — decisões que fluem por transporte isolado.** Visual: linha contínua grossa com
   uma curvatura e uma única ramificação/nó, reaproveitando a linha diagonal do logo; pode virar um "Z" mínimo. Prós:
   sobrevive a 16 px com 2 px de traço e uma só curva; conecta-se ao grafo acíclico, `caps` e "Blood owns decisions;
   std.sys/pkg transport" (`ADR 0023:36-37`); evita a gota genérica. Contras: a 16 px ramificações viram sujeira;
   risco de parecer app de saúde, folha ou rede genérica. Clichê: médio.
3. **Tipagem sanguínea "O" (Zero/O) — verificação e rótulo.** Visual: marca tipográfica/etiqueta de bolsa com um "O"
   (ou "O−") e uma pequena barra de verificação; "O" = Zero e o tipo sanguíneo é classificação verificada, como
   trust/signatures (`ADR 0023:44-47`, `:52`). Prós: excelente legibilidade em 16–32 px, monocromático, diferencia
   ZeroDeck de logotipos de gota e conversa com "fail-closed"/auditoria (`ADR 0024:29-31`). Contras: pode parecer
   produto médico/banco de sangue ou etiqueta fria; precisa de contorno ou selo para não virar só a letra. Clichê:
   baixo-médio.

**Leitura mais forte para desenhar:** começar pela **veia/filamento** (herda geometria e ideia de transporte do logo
atual, escala bem) com o **disco/hemácia "0"** como símbolo secundário, e guardar a **tipagem O** para selo/badge/estado
verificado. Evitar a gota de sangue literal: é o clichê mais gasto e o projeto nunca a usou.
