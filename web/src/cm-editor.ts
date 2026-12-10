// Dynamically loaded CodeMirror 6 editor with OKLCH theme, on-demand language
// packs, and VirtualKeyboard + Hangul IME integration.
import {
  cursorCharLeft,
  cursorCharRight,
  cursorLineDown,
  cursorLineEnd,
  cursorLineStart,
  cursorLineUp,
  cursorPageDown,
  cursorPageUp,
  defaultKeymap,
  deleteCharBackward,
  deleteCharForward,
  deleteGroupBackward,
  deleteToLineEnd,
  deleteToLineStart,
  history,
  historyKeymap,
  indentLess,
  indentMore,
  insertNewlineAndIndent,
  redo,
  selectCharLeft,
  selectCharRight,
  selectLineDown,
  selectLineUp,
  undo,
} from '@codemirror/commands';
import {
  bracketMatching,
  defaultHighlightStyle,
  HighlightStyle,
  indentOnInput,
  syntaxHighlighting,
} from '@codemirror/language';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import { EditorState, type Extension } from '@codemirror/state';
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
  MatchDecorator,
  ViewPlugin,
  type ViewUpdate,
  type Command,
} from '@codemirror/view';
import { tags as t } from '@lezer/highlight';

export interface EditorOptions {
  parent: HTMLElement;
  doc: string;
  path: string;
  wrap: boolean;
  touch: boolean;
  line?: number;
  onChange: (doc: string) => void;
  onSave: () => void;
  onOpenWikilink?: (target: string) => void;
}

export interface EditorHandle {
  text: (value: string, ime?: boolean) => void;
  compose: (value: string) => void;
  key: (k: string) => void;
  copy: () => Promise<void>;
  paste: () => Promise<void>;
  getValue: () => string;
  setValue: (doc: string) => void;
  focus: () => void;
  destroy: () => void;
}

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
  c: async () => (await import('@codemirror/lang-cpp')).cpp(),
  h: async () => (await import('@codemirror/lang-cpp')).cpp(),
  cc: async () => (await import('@codemirror/lang-cpp')).cpp(),
  cpp: async () => (await import('@codemirror/lang-cpp')).cpp(),
  hpp: async () => (await import('@codemirror/lang-cpp')).cpp(),
  go: async () => (await import('@codemirror/lang-go')).go(),
};

async function loadLanguage(path: string): Promise<Extension[]> {
  const ext = path.split('.').pop()?.toLowerCase() ?? '';
  const loader = LANG_LOADERS[ext];
  if (!loader) return [];
  try {
    return [await loader()];
  } catch {
    return [];
  }
}

const overlordTheme = EditorView.theme(
  {
    '&': {
      height: '100%',
      backgroundColor: 'var(--termbg)',
      color: 'var(--fg)',
      fontFamily: 'var(--mono)',
      fontSize: 'var(--editor-font-size, 12px)',
    },
    '.cm-scroller': {
      overflowX: 'hidden',
      overflowY: 'auto',
      fontFamily: 'var(--mono)',
      lineHeight: 'var(--editor-line-height, 1.5)',
      overscrollBehavior: 'contain',
      WebkitOverflowScrolling: 'touch',
    },
    '.cm-content': {
      caretColor: 'var(--work)',
      padding: '10px 0',
    },
    '.cm-line': {
      padding: '0 12px',
    },
    '.cm-cursor, .cm-dropCursor': {
      borderLeftColor: 'var(--work)',
      borderLeftWidth: '2px',
    },
    '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
      backgroundColor: 'var(--tone-68-160-a28)',
    },
    '.cm-activeLine': {
      backgroundColor: 'var(--tone-24-15-a45)',
    },
    '.cm-gutters': {
      backgroundColor: 'var(--bg)',
      color: 'var(--dim)',
      borderRight: '1px solid var(--line)',
      userSelect: 'none',
    },
    '.cm-activeLineGutter': {
      backgroundColor: 'var(--tone-24-15-a60)',
      color: 'var(--fg)',
    },
    '.cm-lineNumbers .cm-gutterElement': {
      padding: '0 8px 0 10px',
      minWidth: '2.5em',
    },
    '.cm-matchingBracket': {
      backgroundColor: 'var(--tone-68-160-a24)',
      outline: '1px solid var(--tone-70-160-a50)',
    },
    '.cm-searchMatch': {
      backgroundColor: 'var(--tone-79-160-75-a25)',
    },
    '.cm-panels': {
      backgroundColor: 'var(--bg)',
      color: 'var(--fg)',
      borderTop: '1px solid var(--line)',
    },
    '.cm-button': {
      backgroundImage: 'none',
      backgroundColor: 'var(--surface)',
      color: 'var(--fg)',
      border: '1px solid var(--line-strong)',
      borderRadius: '4px',
    },
    '.cm-textfield': {
      backgroundColor: 'var(--termbg)',
      color: 'var(--fg)',
      border: '1px solid var(--line-strong)',
      borderRadius: '4px',
      fontSize: '16px',
    },
    '.cm-wikilink': {
      color: 'var(--ink-74-150-245)',
      textDecoration: 'underline',
      textDecorationColor: 'var(--ink-74-150-245-a45)',
      textUnderlineOffset: '2px',
    },
  },
  { dark: true },
);

const WIKILINK_RE = /\[\[([^\]\n|]+?)(?:\|([^\]\n]+?))?\]\]/g;
const wikilinkDecorator = new MatchDecorator({
  regexp: WIKILINK_RE,
  decoration: (match) => {
    const rawTarget = (match[1] ?? '').trim();
    const target = (rawTarget.split('#')[0] ?? '').trim();
    return Decoration.mark({
      class: 'cm-wikilink',
      attributes: target ? { 'data-wikilink': target } : {},
    });
  },
});
const wikilinkPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = wikilinkDecorator.createDeco(view);
    }
    update(update: ViewUpdate): void {
      this.decorations = wikilinkDecorator.updateDeco(update, this.decorations);
    }
  },
  { decorations: (v) => v.decorations },
);

function wikilinkExtensions(path: string, onOpen?: (target: string) => void): Extension[] {
  if (!/\.(?:md|markdown)$/i.test(path)) return [];
  const exts: Extension[] = [wikilinkPlugin];
  if (onOpen) {
    exts.push(
      EditorView.domEventHandlers({
        click(event) {
          if (!event.metaKey && !event.ctrlKey) return false;
          const el = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-wikilink]');
          const target = el?.dataset['wikilink'];
          if (!target) return false;
          event.preventDefault();
          onOpen(target);
          return true;
        },
      }),
    );
  }
  return exts;
}

const touchCursorTheme = EditorView.theme({
  '& > .cm-scroller > .cm-cursorLayer': {
    animation: 'steps(1) cm-blink 1.2s infinite',
  },
  '& > .cm-scroller > .cm-cursorLayer .cm-cursor': {
    display: 'block',
  },
  '& > .cm-scroller > .cm-selectionLayer .cm-selectionBackground': {
    backgroundColor: 'var(--tone-68-160-a28)',
  },
});

const overlordHighlight = HighlightStyle.define([
  { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.moduleKeyword], color: 'var(--ink-75-140-300)' },
  { tag: [t.string, t.special(t.string)], color: 'var(--ink-78-120-145)' },
  { tag: [t.number, t.bool, t.null, t.atom], color: 'var(--ink-80-130-65)' },
  { tag: [t.comment, t.lineComment, t.blockComment], color: 'var(--ink-56-15)', fontStyle: 'italic' },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], color: 'var(--ink-78-140-235)' },
  { tag: [t.typeName, t.className, t.namespace], color: 'var(--ink-81-110-85)' },
  { tag: [t.propertyName, t.attributeName], color: 'var(--ink-80-90-210)' },
  { tag: [t.tagName], color: 'var(--ink-74-140-25)' },
  { tag: [t.heading], color: 'var(--ink-88-110)', fontWeight: '700' },
  { tag: [t.link, t.url], color: 'var(--ink-74-150-245)', textDecoration: 'underline' },
  { tag: [t.emphasis], fontStyle: 'italic' },
  { tag: [t.strong], fontWeight: '700' },
  { tag: [t.strikethrough], textDecoration: 'line-through' },
  { tag: [t.monospace], color: 'var(--ink-82-90-195)' },
  { tag: [t.operator, t.punctuation], color: 'var(--ink-72-20)' },
]);

const VKB_COMMANDS: Readonly<Record<string, Command>> = {
  Enter: insertNewlineAndIndent,
  BSpace: deleteCharBackward,
  DC: deleteCharForward,
  Tab: indentMore,
  BTab: indentLess,
  Up: cursorLineUp,
  Down: cursorLineDown,
  Left: cursorCharLeft,
  Right: cursorCharRight,
  'S-Up': selectLineUp,
  'S-Down': selectLineDown,
  'S-Left': selectCharLeft,
  'S-Right': selectCharRight,
  Home: cursorLineStart,
  End: cursorLineEnd,
  PPage: cursorPageUp,
  NPage: cursorPageDown,
  'C-a': cursorLineStart,
  'C-e': cursorLineEnd,
  'C-k': deleteToLineEnd,
  'C-u': deleteToLineStart,
  'C-w': deleteGroupBackward,
  'C-z': undo,
  'C-y': redo,
};

function scrollToTargetLine(view: EditorView, line: number): void {
  if (line <= 0 || line > view.state.doc.lines) return;
  const target = view.state.doc.line(line);
  view.dispatch({
    selection: { anchor: target.from },
    effects: EditorView.scrollIntoView(target.from, { y: 'center' }),
  });
}

async function copySelection(view: EditorView): Promise<void> {
  const { from, to } = view.state.selection.main;
  const text = from === to ? view.state.doc.toString() : view.state.sliceDoc(from, to);
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    /* clipboard permission unavailable */
  }
}

async function pasteClipboard(insert: (text: string) => void): Promise<void> {
  try {
    const text = await navigator.clipboard.readText();
    if (text) insert(text);
  } catch {
    /* clipboard permission unavailable */
  }
}

async function cutSelection(view: EditorView): Promise<void> {
  const { from, to } = view.state.selection.main;
  if (from === to) return;
  const text = view.state.sliceDoc(from, to);
  view.dispatch({ changes: { from, to, insert: '' }, selection: { anchor: from }, scrollIntoView: true });
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    /* clipboard permission unavailable */
  }
}

const TOUCH_CONTENT_ATTRS = EditorView.contentAttributes.of({
  inputmode: 'none',
  autocomplete: 'off',
  autocorrect: 'off',
  autocapitalize: 'off',
  spellcheck: 'false',
});

function buildKeymap(onSave: () => void): Extension {
  return keymap.of([
    {
      key: 'Mod-s',
      run: () => {
        onSave();
        return true;
      },
    },
    ...defaultKeymap,
    ...historyKeymap,
    ...searchKeymap,
  ]);
}

function buildExtensions(opts: EditorOptions, lang: Extension[], onUpdate: Extension): Extension[] {
  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    drawSelection(),
    indentOnInput(),
    bracketMatching(),
    highlightSelectionMatches(),
    overlordTheme,
    syntaxHighlighting(overlordHighlight),
    syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
    buildKeymap(opts.onSave),
    onUpdate,
    ...lang,
    ...wikilinkExtensions(opts.path, opts.onOpenWikilink),
    EditorView.lineWrapping,
  ];
  if (opts.touch) extensions.push(touchCursorTheme, TOUCH_CONTENT_ATTRS);
  return extensions;
}

class CodeEditorController {
  private readonly opts: EditorOptions;
  private preedit: { from: number; to: number } | null = null;
  private internalDispatch = false;
  private destroyed = false;
  private readonly view: EditorView;

  constructor(opts: EditorOptions, lang: Extension[]) {
    this.opts = opts;
    const onUpdate = EditorView.updateListener.of((update) => {
      if (!this.internalDispatch && (update.docChanged || update.selectionSet)) this.preedit = null;
      if (update.docChanged) this.opts.onChange(update.state.doc.toString());
    });
    const extensions = buildExtensions(opts, lang, onUpdate);
    this.view = new EditorView({
      state: EditorState.create({ doc: opts.doc, extensions }),
      parent: opts.parent,
    });
    if (opts.line) scrollToTargetLine(this.view, opts.line);
  }

  private replaceRange(from: number, to: number, insert: string): void {
    this.internalDispatch = true;
    try {
      this.view.dispatch({
        changes: { from, to, insert },
        selection: { anchor: from + insert.length },
        scrollIntoView: true,
      });
    } finally {
      this.internalDispatch = false;
    }
  }

  readonly insertText = (value: string): void => {
    if (this.destroyed) return;
    const range = this.preedit ?? this.view.state.selection.main;
    this.preedit = null;
    this.replaceRange(range.from, range.to, value);
  };

  readonly composeText = (value: string): void => {
    const base = this.preedit ?? this.view.state.selection.main;
    this.replaceRange(base.from, base.to, value);
    this.preedit = value ? { from: base.from, to: base.from + value.length } : null;
  };

  readonly runKey = (k: string): void => {
    this.preedit = null;
    if (k === 'C-s') {
      this.opts.onSave();
      return;
    }
    if (k === 'C-c') {
      void copySelection(this.view);
      return;
    }
    if (k === 'C-v') {
      void pasteClipboard(this.insertText);
      return;
    }
    if (k === 'C-x') {
      void cutSelection(this.view);
      return;
    }
    VKB_COMMANDS[k]?.(this.view);
  };

  readonly setValue = (doc: string): void => {
    this.preedit = null;
    this.internalDispatch = true;
    try {
      this.view.dispatch({
        changes: { from: 0, to: this.view.state.doc.length, insert: doc },
        selection: { anchor: Math.min(this.view.state.selection.main.anchor, doc.length) },
      });
    } finally {
      this.internalDispatch = false;
    }
  };

  toHandle(): EditorHandle {
    return {
      text: (value) => {
        this.insertText(value);
      },
      compose: this.composeText,
      key: this.runKey,
      copy: () => copySelection(this.view),
      paste: () => pasteClipboard(this.insertText),
      getValue: () => this.view.state.doc.toString(),
      setValue: this.setValue,
      focus: () => {
        this.view.focus();
      },
      destroy: () => {
        this.destroyed = true;
        this.view.destroy();
      },
    };
  }
}

export async function createCodeEditor(opts: EditorOptions): Promise<EditorHandle> {
  const lang = await loadLanguage(opts.path);
  return new CodeEditorController(opts, lang).toHandle();
}
