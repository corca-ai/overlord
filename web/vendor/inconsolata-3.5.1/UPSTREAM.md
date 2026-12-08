# Inconsolata Nerd Font Mono

Nerd Fonts **v3.5.1**, exact `Inconsolata Nerd Font Mono` family (not InconsolataGo).
Regular and Bold faces, all 11,761 cmap entries retained. Approximately 992 KiB per
face, loaded only with the terminal view and cached at versioned URLs.

- Source: https://github.com/ryanoasis/nerd-fonts/releases/tag/v3.5.1
- Archive: https://github.com/ryanoasis/nerd-fonts/releases/download/v3.5.1/Inconsolata.tar.xz
- SHA-256: `be1903b0016d398e3dc5b25814438b8d0fa44ca9e0ac5d9775130f406345d586`
- License: SIL Open Font License 1.1 (OFL.txt from the release).
- Conversion: FontTools 4.61.1, Brotli 1.2.1; TTF → WOFF2, no glyph/metric changes.
- Reproduce: `sh scripts/vendor-font.sh` (requires uv only for maintenance).

Korean/CJK characters absent from the original font use the platform's fallback;
the terminal grid and Nerd Font symbols use the embedded Mono face.
