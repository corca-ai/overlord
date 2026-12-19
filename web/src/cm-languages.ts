// On-demand CodeMirror 6 language loaders for source and configuration files.
import { StreamLanguage, type StreamParser } from '@codemirror/language';
import type { Extension } from '@codemirror/state';

const legacy =
  (load: () => Promise<StreamParser<unknown>>): (() => Promise<Extension>) =>
  async () =>
    StreamLanguage.define(await load());

const shellMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/shell')).shell);
const propertiesMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/properties')).properties);
const diffMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/diff')).diff);
const groovyMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/groovy')).groovy);
const ocamlMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/mllike')).oCaml);
const dockerMode = legacy(async () => (await import('@codemirror/legacy-modes/mode/dockerfile')).dockerFile);

const LANG_LOADERS: Readonly<Record<string, () => Promise<Extension>>> = {
  md: async () => (await import('@codemirror/lang-markdown')).markdown(),
  markdown: async () => (await import('@codemirror/lang-markdown')).markdown(),
  js: async () => (await import('@codemirror/lang-javascript')).javascript(),
  mjs: async () => (await import('@codemirror/lang-javascript')).javascript(),
  cjs: async () => (await import('@codemirror/lang-javascript')).javascript(),
  jsx: async () => (await import('@codemirror/lang-javascript')).javascript({ jsx: true }),
  ts: async () => (await import('@codemirror/lang-javascript')).javascript({ typescript: true }),
  mts: async () => (await import('@codemirror/lang-javascript')).javascript({ typescript: true }),
  cts: async () => (await import('@codemirror/lang-javascript')).javascript({ typescript: true }),
  tsx: async () => (await import('@codemirror/lang-javascript')).javascript({ typescript: true, jsx: true }),
  rs: async () => (await import('@codemirror/lang-rust')).rust(),
  py: async () => (await import('@codemirror/lang-python')).python(),
  html: async () => (await import('@codemirror/lang-html')).html(),
  htm: async () => (await import('@codemirror/lang-html')).html(),
  svelte: async () => (await import('@codemirror/lang-html')).html(),
  vue: async () => (await import('@codemirror/lang-html')).html(),
  css: async () => (await import('@codemirror/lang-css')).css(),
  scss: async () => (await import('@codemirror/lang-css')).css(),
  json: async () => (await import('@codemirror/lang-json')).json(),
  yaml: async () => (await import('@codemirror/lang-yaml')).yaml(),
  yml: async () => (await import('@codemirror/lang-yaml')).yaml(),
  sql: async () => (await import('@codemirror/lang-sql')).sql(),
  xml: async () => (await import('@codemirror/lang-xml')).xml(),
  svg: async () => (await import('@codemirror/lang-xml')).xml(),
  c: async () => (await import('@codemirror/lang-cpp')).cpp(),
  h: async () => (await import('@codemirror/lang-cpp')).cpp(),
  cc: async () => (await import('@codemirror/lang-cpp')).cpp(),
  cpp: async () => (await import('@codemirror/lang-cpp')).cpp(),
  hpp: async () => (await import('@codemirror/lang-cpp')).cpp(),
  go: async () => (await import('@codemirror/lang-go')).go(),
  sh: shellMode,
  bash: shellMode,
  zsh: shellMode,
  fish: shellMode,
  toml: legacy(async () => (await import('@codemirror/legacy-modes/mode/toml')).toml),
  rb: legacy(async () => (await import('@codemirror/legacy-modes/mode/ruby')).ruby),
  swift: legacy(async () => (await import('@codemirror/legacy-modes/mode/swift')).swift),
  java: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).java),
  kt: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).kotlin),
  kts: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).kotlin),
  cs: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).csharp),
  scala: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).scala),
  dart: legacy(async () => (await import('@codemirror/legacy-modes/mode/clike')).dart),
  gradle: groovyMode,
  groovy: groovyMode,
  lua: legacy(async () => (await import('@codemirror/legacy-modes/mode/lua')).lua),
  proto: legacy(async () => (await import('@codemirror/legacy-modes/mode/protobuf')).protobuf),
  hs: legacy(async () => (await import('@codemirror/legacy-modes/mode/haskell')).haskell),
  ml: ocamlMode,
  mli: ocamlMode,
  diff: diffMode,
  patch: diffMode,
  ini: propertiesMode,
  conf: propertiesMode,
  cfg: propertiesMode,
  properties: propertiesMode,
  env: propertiesMode,
  ps1: legacy(async () => (await import('@codemirror/legacy-modes/mode/powershell')).powerShell),
  dockerfile: dockerMode,
};

export async function loadLanguage(path: string): Promise<Extension[]> {
  const base = path.slice(path.lastIndexOf('/') + 1).toLowerCase();
  const ext = base.includes('.') ? (base.split('.').pop() ?? '') : '';
  const loader = base === 'dockerfile' || base.startsWith('dockerfile.') ? dockerMode : LANG_LOADERS[ext];
  if (!loader) return [];
  try {
    return [await loader()];
  } catch {
    return [];
  }
}
