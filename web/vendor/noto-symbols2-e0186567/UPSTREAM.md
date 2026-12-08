# Noto Sans Symbols 2: terminal media controls

Monochrome fallback for U+23F4–U+23FA (seven media controls), including Claude
Code's ⏵ (U+23F5) and ⏺ (U+23FA), missing from Inconsolata Nerd Font Mono.
Only missing glyphs use this face. Terminal cell metrics remain Inconsolata's.

- Source: https://github.com/google/fonts/tree/e01865678215206327c6880911c8693237bb5a7f/ofl/notosanssymbols2
- Original: `NotoSansSymbols2-Regular.ttf`
- Original SHA-256: `7d5fb73b7ca67a6798101741f5d280a3d016a56a197afcd4199dbb57b4b82a21`
- License: SIL Open Font License 1.1, copyright Noto Project Authors (OFL.txt); trailing whitespace normalized.
- Conversion: FontTools 4.61.1 and Brotli 1.2.1; glyph outlines unchanged.
- Reproduce: `sh scripts/vendor-symbols.sh` (requires uv for maintenance only).

The renderer waits for this local WOFF2 before drawing its first frame. No CDN
or runtime network service is needed. Other glyphs, including genuine emoji
outside this media-control range and CJK fallback, are unaffected.
