# Identidade aplicada: Emblema (hexágono + Z)

Registro da troca de identidade visual aplicada sobre a base `main` em `8f4e06b`.
As notas [`brand-surface.md`](brand-surface.md) e [`blood-brief.md`](blood-brief.md) são
auditorias históricas da marca anterior (squircle com gradiente rosa-carmim) e foram mantidas sem
reescrita; onde elas descrevem o logo/banners antigos, valem apenas como registro.

## Marca aprovada

- **Emblema:** hexágono osso `#f4e9ea` com um **Z** angular sangue `#c1121f`, sobre tinta `#0a0507`
  (`docs/assets/logo.svg`, 152×152, tile raio 32).
- **Variante inversa:** hexágono sangue `#c1121f` e Z tinta `#0a0507` para fundo claro.
- **Banners:** `docs/assets/banner-dark.svg` e `docs/assets/banner-light.svg` (880×240, texto em
  curvas) vieram dos arquivos finais aprovados em
  `/root/workspace/concepts/zerodeck-05/handover/` — copiados sem redesenho, reexportação ou
  recoloração. Tagline, descritor e `<title>`/`aria-label` foram preservados.
- **Badge Blood:** `docs/assets/badge-blood.svg` agora é gerado por
  `website/scripts/generate-badge.mjs`, que lê `toolchain` de `workspace.blood` e usa sangue
  `#c1121f`, tinta `#1a0a0d` e texto osso `#f4e9ea`. A checagem `--check` roda em
  `pnpm --dir website check` (portanto em `just check-website` e no CI) e falha se o badge divergir
  do toolchain.
- **Landing:** `website/src/pages/index.astro` deriva o fato `Blood <versão>` de
  `website/src/lib/blood-version.ts`, a mesma leitura de `workspace.blood`, sem número duplicado.

## Escopo preservado

`packages/terminal/theme.blood` (laranja de acento e vermelho `Danger` do TUI) e `frontend/`
não foram alterados nesta troca. Os testes de integridade da marca vivem em
`website/tests/brand.test.ts` e `website/tests/dist.test.ts`.
