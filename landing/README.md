# oo Landing Site

Static landing page for **[oo-app.pages.dev](https://oo-app.pages.dev)** — handles contact invites, device pairing redirects, and marketing.

Built with [Astro](https://astro.build) + [Tailwind CSS v4](https://tailwindcss.com) + [DaisyUI 5](https://daisyui.com) (bumblebee theme) to match the app's look and feel.

## Quick Start

```bash
cd landing
npm install
npm run dev        # http://localhost:4321
```

## Commands

| Command | Action |
|---------|--------|
| `npm run dev` | Start dev server at `localhost:4321` with HMR |
| `npm run build` | Build static site to `dist/` |
| `npm run preview` | Preview production build locally |

## Deploy

Hosted on [Cloudflare Pages](https://pages.cloudflare.com) (free tier) with **Git integration** — pushes to `main` that touch `landing/` auto-deploy.

### Setup (one-time)

1. Go to [Cloudflare Dashboard](https://dash.cloudflare.com) → Pages → Create a project → Connect to Git
2. Select the `debanjanbasu/oo` repository
3. Configure build settings:
   - **Root directory**: `landing`
   - **Build command**: `npm run build`
   - **Build output directory**: `dist`
4. Save and deploy

Preview deployments are created automatically for pull requests.

Production URL: **https://oo-app.pages.dev**

## Pages

| Route | Purpose |
|-------|---------|
| `/` | Marketing home + client-side fragment handler |
| `/#c/{username}/{dht_key}` | Contact invite — shows "Connect with @user", deep link to app, copyable identity |
| `/#p/{payload}` | Device pairing — deep link redirect to `oo://pair?data=...` |
| `/privacy/` | Privacy policy |
| `/terms/` | Terms of service |

Fragment-based routing (`#c/`, `#p/`) means invite data never hits the server — privacy-preserving by design.

Universal/App Link note: Apple and Android association files cannot match fragments, so `public/.well-known/apple-app-site-association` and `public/.well-known/assetlinks.json` must use the real path forms (`/c/*`, `/p/*`) that production universal/app-link routing will expose.

## Theme

Matches the Dioxus app exactly:

- **Font**: IBM3270 monospace (self-hosted woff2 at `public/fonts/`)
- **Theme**: DaisyUI 5 bumblebee (gold accent on light base)
- **Icons**: `@iconify/tailwind4` with `line-md` and `heroicons` prefixes
- **CSS**: Tailwind v4 CSS-first config via `@tailwindcss/vite`

All theme tokens are defined in `src/styles/global.css` mirroring `tailwind.css` in the app root.

## Structure

```
landing/
├── public/
│   ├── fonts/3270-Regular.woff2       # IBM3270 font
│   ├── .well-known/
│   │   ├── apple-app-site-association # iOS Universal Links
│   │   └── assetlinks.json            # Android App Links
│   └── _headers                       # Cloudflare Pages headers
├── src/
│   ├── layouts/Base.astro             # HTML shell with theme setup
│   ├── pages/
│   │   ├── index.astro                # Home + invite/pairing JS handler
│   │   ├── privacy/index.astro        # Privacy policy
│   │   └── terms/index.astro          # Terms of service
│   └── styles/global.css              # Tailwind + DaisyUI + font config
├── astro.config.mjs                   # Astro config with Tailwind vite plugin
├── package.json
├── tsconfig.json
└── .gitignore
```

## App Integration

The Dioxus app generates share URLs pointing here:

- **Contact**: `https://oo-app.pages.dev/#c/{username}/{dht_key}` via `share::contact_share_url()`
- **Pairing**: `https://oo-app.pages.dev/#p/{payload}` via `share::pairing_share_url()`
- **Compact identity**: `oo:{username}#{dht_key}` via `share::compact_identity()` (offline sharing)

The `SHARE_BASE_URL` constant lives in `src/helpers/platform/share.rs`.

## Deep Links

The landing page attempts to open the native app via `oo://` scheme:

- `oo://chat?user={username}&dht={dht_key}` — contact invite
- `oo://pair?data={payload}` — device pairing

If the app isn't installed, the page shows app store buttons as fallback.

## Release Blockers: Universal Links / App Links

App association files in `public/.well-known/` are intentionally blocked for release in this workspace because the production signing identifiers are not checked in.

- `apple-app-site-association` currently uses `RELEASE_BLOCKER_APPLE_TEAM_ID.com.oo`. Replace `RELEASE_BLOCKER_APPLE_TEAM_ID` with the real 10-character Apple Team ID for bundle identifier `com.oo` before shipping.
- `assetlinks.json` currently uses `RELEASE_BLOCKER_ANDROID_SHA256_CERT_FINGERPRINT`. Replace it with the real colon-delimited SHA-256 fingerprint(s) for the production Android signing certificate(s) used to ship package `com.oo` (for Google Play, use the Play App Signing certificate fingerprint).
- Keep the association path rules on `/c/*` and `/p/*`; fragment patterns like `/#c/*` and `/#p/*` will never verify.
