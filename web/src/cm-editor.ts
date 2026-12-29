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
  indentUnit,
  syntaxHighlighting,
} from '@codemirror/language';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import { EditorState, type Extension, type StateEffect } from '@codemirror/state';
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
import { loadLanguage } from './cm-languages';

export type Place = StateEffect<unknown>;

export interface EditorOptions {
  parent: HTMLElement;
  doc: string;
  path: string;
  wrap: boolean;
  touch: boolean;
  line?: number;
  /** Where another editor of the same text was, rather than `line`. */
  place?: Place | undefined;
  readOnly?: boolean;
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
  goTo: (line: number) => void;
  /** What it is scrolled to. */
  place: () => Place;
  focus: () => void;
  destroy: () => void;
}

const overlordTheme = EditorView.theme({
  '&': {
    height: '100%',
    backgroundColor: 'var(--ground)',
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
    backgroundColor: 'oklch(from var(--work) l c h / 0.28)',
  },
  '.cm-activeLine': {
    backgroundColor: 'var(--veil-faint)',
  },
  '.cm-gutters': {
    backgroundColor: 'var(--bg)',
    color: 'var(--dim)',
    borderRight: '1px solid var(--line)',
    userSelect: 'none',
  },
  '.cm-activeLineGutter': {
    backgroundColor: 'var(--veil-faint)',
    color: 'var(--fg)',
  },
  '.cm-lineNumbers .cm-gutterElement': {
    padding: '0 8px 0 10px',
    minWidth: '2.5em',
  },
  '.cm-matchingBracket': {
    backgroundColor: 'oklch(from var(--work) l c h / 0.24)',
    outline: '1px solid oklch(from var(--work) l c h / 0.5)',
  },
  '.cm-searchMatch': {
    backgroundColor: 'oklch(from var(--match) l c h / 0.25)',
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
    backgroundColor: 'var(--ground)',
    color: 'var(--fg)',
    border: '1px solid var(--line-strong)',
    borderRadius: '4px',
    fontSize: '16px',
  },
  '.cm-wikilink': {
    color: 'var(--work)',
    textDecoration: 'underline',
    textDecorationColor: 'oklch(from var(--work) l c h / 0.45)',
    textUnderlineOffset: '2px',
  },
});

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
    backgroundColor: 'oklch(from var(--work) l c h / 0.28)',
  },
});

const overlordHighlight = HighlightStyle.define([
  { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.moduleKeyword], color: 'var(--syntax-keyword)' },
  { tag: [t.string, t.special(t.string)], color: 'var(--syntax-string)' },
  { tag: [t.number, t.bool, t.null, t.atom], color: 'var(--syntax-number)' },
  { tag: [t.comment, t.lineComment, t.blockComment], color: 'var(--dim)', fontStyle: 'italic' },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], color: 'var(--syntax-function)' },
  { tag: [t.typeName, t.className, t.namespace], color: 'var(--syntax-type)' },
  { tag: [t.propertyName, t.attributeName], color: 'var(--syntax-property)' },
  { tag: [t.special(t.variableName), t.definition(t.variableName)], color: 'var(--syntax-property)' },
  { tag: [t.meta], color: 'var(--syntax-meta)' },
  { tag: [t.inserted], color: 'var(--added-fg)' },
  { tag: [t.deleted], color: 'var(--removed-fg)' },
  { tag: [t.tagName], color: 'var(--syntax-tag)' },
  { tag: [t.heading], color: 'var(--accent-ink)', fontWeight: '700' },
  { tag: [t.link, t.url], color: 'var(--work)', textDecoration: 'underline' },
  { tag: [t.emphasis], fontStyle: 'italic' },
  { tag: [t.strong], fontWeight: '700' },
  { tag: [t.strikethrough], textDecoration: 'line-through' },
  { tag: [t.monospace], color: 'var(--syntax-property)' },
  { tag: [t.operator, t.punctuation], color: 'var(--fg-muted)' },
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
  if (from === to || view.state.readOnly) return;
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

function buildKeymap(onSave: () => void, readOnly = false): Extension {
  return keymap.of([
    ...(readOnly
      ? []
      : [
          {
            key: 'Mod-s',
            run: () => {
              onSave();
              return true;
            },
          },
        ]),
    ...defaultKeymap,
    ...historyKeymap,
    ...searchKeymap,
  ]);
}

const TABBED = /(?:\.go|\.mk|(?:^|\/)(?:GNU)?[Mm]akefile)$/;
const FOUR_WIDE = /\.(?:py|rs|java|kt|swift|c|h|cc|cpp|hpp|cs|php|zig)$/i;
/** By how much a line is set in more than the one before it: a tab, some spaces, or '' for
 *  neither. One space is the text of a comment, more than eight an alignment. */
function step(blank: string, before: number): string {
  if (blank.startsWith('\t')) return '\t';
  const deeper = blank.length - before;
  return deeper > 1 && deeper <= 8 ? ' '.repeat(deeper) : '';
}
/** What one level is in this file: what most of its indented lines go in by. A file with none
 *  gets what its language is usually written with. */
function indentOf(doc: string, path: string): string {
  const seen = new Map<string, number>();
  let before = 0;
  for (const line of doc.split('\n', 2000)) {
    if (!line.trim()) continue;
    const [blank] = /^[ \t]*/.exec(line)!;
    const unit = step(blank, before);
    before = blank.length;
    if (unit) seen.set(unit, (seen.get(unit) ?? 0) + 1);
  }
  const [most] = [...seen].sort((a, b) => b[1] - a[1]);
  if (most) return most[0];
  return TABBED.test(path) ? '\t' : ' '.repeat(FOUR_WIDE.test(path) ? 4 : 2);
}
/** As the document counts: every line break is one character there. */
const unified = (text: string): string => text.replace(/\r\n?/g, '\n');

function buildExtensions(opts: EditorOptions, lang: Extension[], onUpdate: Extension): Extension[] {
  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    drawSelection(),
    indentOnInput(),
    indentUnit.of(indentOf(opts.doc, opts.path)),
    bracketMatching(),
    highlightSelectionMatches(),
    overlordTheme,
    EditorView.darkTheme.of(document.documentElement.dataset['theme'] !== 'light'),
    syntaxHighlighting(overlordHighlight),
    syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
    buildKeymap(opts.onSave, opts.readOnly),
    onUpdate,
    ...lang,
    ...wikilinkExtensions(opts.path, opts.onOpenWikilink),
    EditorView.lineWrapping,
  ];
  if (opts.readOnly) extensions.push(EditorState.readOnly.of(true), EditorView.editable.of(false));
  else if (opts.touch) extensions.push(touchCursorTheme, TOUCH_CONTENT_ATTRS);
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
      ...(opts.place && { scrollTo: opts.place }),
    });
    if (opts.line && !opts.place) scrollToTargetLine(this.view, opts.line);
  }

  private replaceRange(from: number, to: number, value: string): void {
    const insert = unified(value);
    // Only the editor's own keys respect this by themselves.
    if (this.view.state.readOnly) return;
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
    // Nothing was being composed: what is selected stays.
    if (!value && !this.preedit) return;
    const base = this.preedit ?? this.view.state.selection.main;
    this.replaceRange(base.from, base.to, value);
    this.preedit = value && !this.view.state.readOnly ? { from: base.from, to: base.from + value.length } : null;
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

  readonly setValue = (value: string): void => {
    const doc = unified(value);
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
      goTo: (line) => {
        scrollToTargetLine(this.view, line);
      },
      place: () => this.view.scrollSnapshot(),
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
