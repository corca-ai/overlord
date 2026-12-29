import assert from 'node:assert/strict';
import { test } from 'node:test';
import { forceParsing } from '@codemirror/language';
import { EditorView } from '@codemirror/view';
import './page/page';
import type { EditorHandle } from '../web/src/cm-editor';

const { createCodeEditor } = await import('../web/src/cm-editor');

const edit = (doc: string, path: string, line = 0): Promise<EditorHandle> => {
  const parent = document.createElement('div');
  document.body.append(parent);
  return createCodeEditor({
    parent,
    doc,
    path,
    wrap: true,
    touch: true,
    line,
    onChange: () => {},
    onSave: () => {},
  });
};

test('a new line is set in as the file is', async () => {
  const cases: [path: string, doc: string, line: number, added: string][] = [
    ['a.go', 'func f() {\n\tx := 1\n}\n', 1, '\n\ty'],
    ['a.py', 'def f():\n    x = 1\n\n\ndef g():', 5, '\n    y'],
    ['a.py', 'def f():\n\tx = 1\n\n\ndef g():', 5, '\n\ty'],
    ['a.rs', 'fn f() {', 1, '\n    y'],
    ['a.ts', '/**\n * About\n * this\n */\nif (a) {\n   b();\n}\nif (c) {', 8, '\n   y'],
    ['a.ts', 'if (a) {', 1, '\n  y'],
  ];
  for (const [path, doc, line, added] of cases) {
    const editor = await edit(doc, path, line);
    // On a busy machine the editor may not have read the file by the first key.
    forceParsing(EditorView.findFromDOM(document.body.lastElementChild as HTMLElement)!, doc.length, 5000);
    editor.key('End');
    editor.key('Enter');
    editor.text('y');
    const lines = doc.split('\n');
    lines[line - 1] += added;
    assert.equal(editor.getValue(), lines.join('\n'), path);
    editor.destroy();
  }
});

test('text with other line breaks goes in, and the cursor stays behind it', async () => {
  const editor = await edit('abc', 'a.txt');
  editor.text('1\r\n2\r\n');
  editor.text('X');
  assert.equal(editor.getValue(), '1\n2\nXabc');
  editor.destroy();
  const late = await edit('a\nb\nc\nd\ne', 'a.log', 5);
  late.setValue('a\r\nb\r\nc');
  assert.equal(late.getValue(), 'a\nb\nc');
  late.destroy();
});

test('a file that may only be read takes no keys from the keyboard of the page', async () => {
  const parent = document.createElement('div');
  const none = (): void => {};
  const opts = { parent, doc: 'x', path: 'x.txt', wrap: true, touch: true, onOpenWikilink: none };
  const handle = await createCodeEditor({ ...opts, readOnly: true, onChange: none, onSave: none });
  handle.text('q');
  handle.compose('ㅎ');
  handle.key('C-x');
  assert.equal(handle.getValue(), 'x');
  handle.destroy();
});

test('text selected in a file stays when the keyboard goes to another field', async () => {
  const parent = document.createElement('div');
  const none = (): void => {};
  const handlers = { onOpenWikilink: none, onChange: none, onSave: none };
  const handle = await createCodeEditor({ parent, doc: 'alpha', path: 'x.txt', wrap: true, touch: true, ...handlers });
  EditorView.findFromDOM(parent.querySelector<HTMLElement>('.cm-editor')!)!.dispatch({
    selection: { anchor: 0, head: 3 },
  });
  handle.compose('');
  assert.equal(handle.getValue(), 'alpha');
  handle.compose('ㅎ');
  handle.compose('');
  assert.equal(handle.getValue(), 'ha');
  handle.destroy();
});
