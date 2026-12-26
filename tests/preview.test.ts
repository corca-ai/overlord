import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  baseName,
  fileQuery,
  fileSize,
  opensInTab,
  parseFileInfo,
  shownType,
  viewOf,
  viewUrl,
  type FileInfo,
} from '../web/src/files';
import { parseInline, parseMarkdown, type Block, type Inline } from '../web/src/markdown';
import { fileTarget, wikilinkPath } from '../web/src/markdown-inline';
import { renderMathSvg } from '../web/src/md-render';
import { formatPickedElement, injectInspectShim, parseInspectPick, relativePath } from '../web/src/html-inspect';
import { markdownElementSelector } from '../web/src/md-inspect';
import { loadLanguage } from '../web/src/cm-languages';

test("the host's answer about a file is read strictly", () => {
  assert.equal(parseFileInfo({ exists: false }), null);
  assert.equal(parseFileInfo({ exists: 'yes', path: '/x.png' }), null);
  assert.deepEqual(
    parseFileInfo({
      exists: true,
      path: '/w/docs/plan.md',
      size: 12,
      kind: 'text',
      mime: 'text/plain; charset=utf-8',
      previewable: true,
    }),
    { path: '/w/docs/plan.md', size: 12, kind: 'text', mime: 'text/plain; charset=utf-8', previewable: true },
  );
  assert.throws(() =>
    parseFileInfo({
      exists: true,
      path: '/x.exe',
      size: 1,
      kind: 'program',
      mime: 'application/octet-stream',
      previewable: true,
    }),
  );
  assert.equal(fileQuery('%1', 'docs/a b+c&d.md'), '/api/file?pane=%251&path=docs%2Fa%20b%2Bc%26d.md');
  assert.equal(fileQuery('%1', '~/x.png', true), '/api/file?pane=%251&path=~%2Fx.png&meta=1');
  assert.equal(
    parseFileInfo({
      exists: true,
      path: '/w/index.html',
      size: 10,
      kind: 'text',
      mime: 'text/plain; charset=utf-8',
      previewable: true,
      view_token: 'abc123',
    })?.viewToken,
    'abc123',
  );
  assert.equal(
    viewUrl('https://h.ts.net', '%3', '/w/index.html', 'abc123'),
    'https://h.ts.net/view/abc123/3/w/index.html',
  );
  assert.equal(viewUrl('', '%3', '/w/index.html'), '/view/3/w/index.html');
});

test('fetched bytes are only ever shown as an image, a PDF or text, whatever the host called them', () => {
  const info = (kind: FileInfo['kind'], mime: string): FileInfo => ({
    path: '/x',
    size: 1,
    kind,
    mime,
    previewable: true,
  });
  assert.equal(shownType(info('image', 'image/png')), 'image/png');
  assert.equal(shownType(info('pdf', 'text/html')), 'application/pdf');
  for (const mime of ['text/html', 'text/plain; charset=utf-8', 'image/svg+xml', 'application/xhtml+xml']) {
    assert.equal(shownType(info('text', mime)), 'text/plain;charset=utf-8');
  }
  assert.equal(shownType(info('image', 'text/html')), 'application/octet-stream');
  assert.ok(opensInTab(info('image', 'image/png')));
  assert.ok(opensInTab(info('pdf', 'application/pdf')));
  assert.ok(opensInTab(info('text', 'text/html')));
  assert.ok(!opensInTab(info('image', 'image/svg+xml')));
  assert.ok(!opensInTab(info('image', 'text/html')));
  assert.deepEqual(['/a/b/shot 1.png', 'plan.md', '/'].map(baseName), ['shot 1.png', 'plan.md', '/']);
  const view = (path: string, kind: FileInfo['kind'] = 'text'): string => viewOf({ ...info(kind, ''), path });
  assert.deepEqual(
    [
      view('/a/README.md'),
      view('/a/x.MARKDOWN'),
      view('/a/main.rs'),
      view('/a/notes.txt'),
      view('/a/page.html'),
      view('/a/report.HTM'),
      view('/a/x.png', 'image'),
      view('/a/x.pdf', 'pdf'),
    ],
    ['markdown', 'markdown', 'code', 'text', 'html', 'html', 'image', 'pdf'],
  );
  assert.deepEqual([0, 1023, 1024, 1536, 10 * 1024, 5 * 1024 * 1024, 16 * 1024 * 1024].map(fileSize), [
    '0 B',
    '1023 B',
    '1.0 KB',
    '1.5 KB',
    '10 KB',
    '5.0 MB',
    '16 MB',
  ]);
});

const inline = (nodes: readonly Inline[]): string =>
  nodes
    .map((n) =>
      n.t === 'text'
        ? n.v
        : n.t === 'code'
          ? `<code>${n.v}</code>`
          : n.t === 'math'
            ? `<math${n.display ? ' block' : ''}>${n.v}</math>`
            : n.t === 'br'
              ? '<br>'
              : n.t === 'link'
                ? `<a ${n.href}>${inline(n.c)}</a>`
                : n.t === 'file'
                  ? `<file ${n.path}${n.line ? `:${n.line}` : ''}>${inline(n.c)}</file>`
                  : n.t === 'image'
                    ? `<img ${n.external ? 'ext ' : ''}${n.src}>${n.alt}</img>`
                    : n.t === 'wikilink'
                      ? `<wiki ${n.target}>${n.label}</wiki>`
                      : `<${n.t}>${inline(n.c)}</${n.t}>`,
    )
    .join('');
const block = (b: Block): string =>
  b.t === 'heading'
    ? `<h${b.level}>${inline(b.c)}`
    : b.t === 'p'
      ? `<p>${inline(b.c)}`
      : b.t === 'code'
        ? `<pre ${b.lang}>${b.v}`
        : b.t === 'math'
          ? `<math-block>${b.v}</math-block>`
          : b.t === 'hr'
            ? '<hr>'
            : b.t === 'quote'
              ? `<quote>${b.c.map(block).join('')}</quote>`
              : b.t === 'list'
                ? `<${b.ordered ? `ol ${b.start}` : 'ul'}>${b.items.map((i) => `<li${i.checked === null ? '' : i.checked ? ' x' : ' o'}>${i.c.map(block).join('')}`).join('')}</list>`
                : `<table ${b.align.join(',')}>${[b.head, ...b.rows].map((row) => row.map(inline).join('|')).join('/')}`;
const md = (source: string): string => parseMarkdown(source).map(block).join('');
const text = (source: string): string => inline(parseInline(source));

test('inline marks: code, emphasis, links; nothing else is interpreted', () => {
  assert.equal(
    text('plain `code` and ``a ` b`` and `` ` ``'),
    'plain <code>code</code> and <code>a ` b</code> and <code>`</code>',
  );
  assert.equal(
    text('**bold** *em* _em_ __bold__ ~~gone~~ ***both***'),
    '<strong>bold</strong> <em>em</em> <em>em</em> <strong>bold</strong> <del>gone</del> <strong><em>both</em></strong>',
  );
  assert.equal(
    text('*a **b** c* and **a *b* c**'),
    '<em>a <strong>b</strong> c</em> and <strong>a <em>b</em> c</strong>',
  );
  assert.equal(
    text('snake_case_name and file_name.py, 2 * 3 * 4, a ** b, *open, ~one~, `*not*`'),
    'snake_case_name and file_name.py, 2 * 3 * 4, a ** b, *open, ~one~, <code>*not*</code>',
  );
  assert.equal(
    text('[docs](https://example.com/a_(b)) and <https://example.com/x> and https://example.com/y, done.'),
    '<a https://example.com/a_(b)>docs</a> and <a https://example.com/x>https://example.com/x</a> and <a https://example.com/y>https://example.com/y</a>, done.',
  );
  assert.equal(
    text('[**bold** link](https://example.com "title")'),
    '<a https://example.com><strong>bold</strong> link</a>',
  );
  assert.equal(
    text(
      '[run](javascript:alert(1)) [file](../secret.md) [mail](mailto:a@example.com) ![shot](https://example.com/a.png) ![](x.png) ![bad](javascript:alert(1))',
    ),
    'run <file ../secret.md>file</file> mail <img ext https://example.com/a.png>shot</img> <img x.png></img> [bad]',
  );
  assert.equal(
    text('<script>alert(1)</script> <img src=x onerror=alert(1)> &lt; <b>'),
    '<script>alert(1)</script> <img src=x onerror=alert(1)> &lt; <b>',
  );
  assert.equal(text('a\\*b\\_c \\`d\\` \\[e\\] back\\slash'), 'a*b_c `d` [e] back\\slash');
  assert.equal(
    text('soft\nbreak and hard  \nbreak and back\\\nslash'),
    'soft break and hard<br>break and back<br>slash',
  );
  assert.equal(text(''), '');
  assert.equal(text('   '), '');
});

test('blocks: headings, paragraphs, code, rules and quotes', () => {
  assert.equal(
    md('# Title\n\nFirst\nparagraph.\n\n## Sub ##\n###### deep\n#notheading\n\nSetext\n======\n\nSecond\n------\n'),
    '<h1>Title<p>First paragraph.<h2>Sub<h6>deep<p>#notheading<h1>Setext<h2>Second',
  );
  assert.equal(
    md('```rust\nfn main() {\n    **not bold**\n}\n```\ntext\n~~~\n```\nstill code\n~~~\n'),
    '<pre rust>fn main() {\n    **not bold**\n}<p>text<pre >```\nstill code',
  );
  assert.equal(md('unclosed\n```\ncode to the end'), '<p>unclosed<pre >code to the end');
  assert.equal(md('a\n\n---\n\n***\n___\nb'), '<p>a<hr><hr><hr><p>b');
  assert.equal(
    md('> quoted **text**\n> - item\n\nafter'),
    '<quote><p>quoted <strong>text</strong><ul><li><p>item</list></quote><p>after',
  );
  assert.equal(md('line one\r\nline two\r\n\r\nnext'), '<p>line one line two<p>next');
  assert.equal(
    md('<div onclick="x()">\n<script>alert(1)</script>\n</div>'),
    '<p><div onclick="x()"> <script>alert(1)</script> </div>',
  );
  assert.equal(
    md(
      'before\n\n<!-- hidden block -->\n\n<!--\nmulti-line\ncomment\n-->\n\na<!-- inline -->b\n\n```html\n<!-- kept in code -->\n```',
    ),
    '<p>before<p>ab<pre html><!-- kept in code -->',
  );
  assert.equal(text('hi <!-- note -->there and `<!-- code -->`'), 'hi there and <code><!-- code --></code>');
  assert.equal(md(''), '');
  assert.equal(md('\n\n  \n'), '');
});

test('lists nest by indentation, continue across lines, and carry task boxes', () => {
  assert.equal(md('- one\n- two\n  continued\n- three'), '<ul><li><p>one<li><p>two continued<li><p>three</list>');
  assert.equal(
    md('1. first\n2. second\n\n10) other list'),
    '<ol 1><li><p>first<li><p>second</list><ol 10><li><p>other list</list>',
  );
  assert.equal(
    md('- a\n  - b\n    - c\n  - d\n- e'),
    '<ul><li><p>a<ul><li><p>b<ul><li><p>c</list><li><p>d</list><li><p>e</list>',
  );
  assert.equal(
    md('- [x] done\n- [ ] todo\n- [X] also\n- plain [x]'),
    '<ul><li x><p>done<li o><p>todo<li x><p>also<li><p>plain [x]</list>',
  );
  assert.equal(md('1. step\n\n   ```sh\n   run\n   ```\n\n2. next'), '<ol 1><li><p>step<pre sh>run<li><p>next</list>');
  assert.equal(md('* a\n\n* b\n\npara'), '<ul><li><p>a<li><p>b</list><p>para');
  assert.equal(md('- item\nnot indented'), '<ul><li><p>item</list><p>not indented');
  assert.equal(md('text\n- list right after'), '<p>text<ul><li><p>list right after</list>');
});

test('tables keep their columns, alignment and inline marks', () => {
  assert.equal(
    md('| name | size |\n|:-----|-----:|\n| `a.png` | 1 KB |\n| **b** | 2 \\| 3 |\n\nafter'),
    '<table left,right>name|size/<code>a.png</code>|1 KB/<strong>b</strong>|2 | 3<p>after',
  );
  assert.equal(md('a | b | c\n:-:|---|---\n1 | 2\n1 | 2 | 3 | 4'), '<table center,,>a|b|c/1|2|/1|2|3');
  assert.equal(md('not | a table\njust text'), '<p>not | a table just text');
});

test('unmatched markers remain readable at document size', () => {
  const brackets = '['.repeat(32_000);
  assert.equal(text(brackets), brackets);
  const emphasis = '*a '.repeat(10_000);
  assert.equal(inline(parseInline(emphasis)), emphasis.trimEnd());
  assert.equal(md('~~~' + ' '.repeat(8000) + '`'), '<p>~~~' + ' '.repeat(8000) + '`');
  assert.equal(md('a | b\n' + ' '.repeat(8000) + 'not a divider'), '<p>a | b not a divider');
});

test('excessive nesting and element counts show the complete source instead of crashing the preview', () => {
  for (const source of ['> '.repeat(5000) + 'still readable', '- item\n'.repeat(12_000)]) {
    assert.deepEqual(parseMarkdown(source), [{ t: 'code', lang: '', v: source }]);
  }
  const normal =
    '# Heading\n\n' + 'A paragraph with **bold**, [a link](https://example.com) and `code`.\n\n'.repeat(100);
  const parsed = parseMarkdown(normal);
  assert.equal(parsed.length, 101);
  assert.equal(parsed[0]!.t, 'heading');
  assert.equal(parsed[100]!.t, 'p');
  let nested = 'still readable';
  for (let i = 0; i < 100; i++) nested = `[${nested}](https://example.com)`;
  assert.deepEqual(parseInline(nested), [{ t: 'text', v: nested }]);
  const began = performance.now();
  assert.equal(parseMarkdown(`# a${' '.repeat(30_000)}b`)[0]!.t, 'heading');
  assert.equal(parseMarkdown('forty characters of ordinary, plain text\n'.repeat(25_000)).length, 1);
  assert.ok(performance.now() - began < 1500, 'long headings and paragraphs take no time');
  const prose = 'A **heading**\n\n' + 'This is ordinary prose. '.repeat(50_000);
  assert.equal(parseMarkdown(prose)[0]!.t, 'p');
  assert.equal(parseMarkdown(prose)[1]!.t, 'p', 'a long paragraph with few elements still keeps its formatting');
});

test('inline and block math parse cleanly without misreading currency', () => {
  assert.equal(text('Euler $e^{i\\pi}+1=0$ and \\(a+b\\)'), 'Euler <math>e^{i\\pi}+1=0</math> and <math>a+b</math>');
  assert.equal(text('Price is $5 and $10, or \\$20'), 'Price is $5 and $10, or $20');
  assert.equal(text('inline $$x^2$$ done'), 'inline <math block>x^2</math> done');
  assert.equal(md('$$\n\\sum_{i=1}^n i\n$$'), '<math-block>\\sum_{i=1}^n i</math-block>');
  assert.equal(md('$$E = mc^2$$'), '<math-block>E = mc^2</math-block>');
  assert.equal(md('\\[\na^2 + b^2 = c^2\n\\]'), '<math-block>a^2 + b^2 = c^2</math-block>');
  assert.equal(md('```math\n\\int_0^1 x\\,dx\n```'), '<math-block>\\int_0^1 x\\,dx</math-block>');
});

test('Obsidian wikilinks parse plain, aliased, and heading-anchored forms', () => {
  assert.equal(
    text('See [[Architecture]] and [[Coding standard|Style Guide]]'),
    'See <wiki Architecture>Architecture</wiki> and <wiki Coding standard>Style Guide</wiki>',
  );
  assert.equal(
    text('Jump to [[Note#Section|Sec]] or [[Note#Top]]'),
    'Jump to <wiki Note>Sec</wiki> or <wiki Note>Note#Top</wiki>',
  );
  assert.equal(text('Malformed [[a\nb]] and [[]] stay text'), 'Malformed [[a b]] and [[]] stay text');
  assert.equal(wikilinkPath('ABC'), './ABC.md');
  assert.equal(wikilinkPath('sub/ABC'), './sub/ABC.md');
  assert.equal(wikilinkPath('../ABC'), '../ABC.md');
  assert.equal(wikilinkPath('/repo/ABC'), '/repo/ABC.md');
  assert.equal(wikilinkPath('photo.png'), './photo.png');
});

test('Markdown links to files of the host keep their path and line; other targets keep their text', () => {
  assert.equal(
    text('[guide](docs/Guide.md) [abs](/repo/a.ts#L40) [sec](./b.md#usage) ![shot](img/a.png)'),
    '<file docs/Guide.md>guide</file> <file /repo/a.ts:40>abs</file> <file ./b.md>sec</file> <img img/a.png>shot</img>',
  );
  assert.equal(
    text('[spaced](<docs/My Guide.md>) [encoded](My%20Guide.md) [bad](100%.md)'),
    '<file docs/My Guide.md>spaced</file> <file My Guide.md>encoded</file> <file 100%.md>bad</file>',
  );
  assert.equal(
    text('[top](#top) [mail](mailto:a@example.com) [ftp](ftp://host/a) [net](//host/a) [none]()'),
    'top mail ftp net none',
  );
  assert.deepEqual(fileTarget('src/a.ts#L12-L20'), { path: 'src/a.ts', line: 12 });
  assert.equal(fileTarget('C:\\notes.md'), null);
});

test('MathJax and Pele render SVG output', async () => {
  const mathSvg = await renderMathSvg('\\frac{1}{2}', false);
  assert.match(mathSvg, /<svg[\s>]/);
  const { render } = await import('pele');
  const { svg } = render('flowchart LR\n  A[Start] --> B[End]');
  assert.match(svg, /<svg[\s>]/);
});

test('html-inspect formats relative path, selector, text, and injects srcdoc shim', () => {
  assert.equal(relativePath('/repo/web/index.html', '/repo'), 'web/index.html');
  assert.equal(relativePath('/repo/web/index.html', '/repo/'), 'web/index.html');
  assert.equal(relativePath('/other/page.html', '/repo'), '/other/page.html');
  assert.equal(
    formatPickedElement('/repo/docs/demo.html', '/repo', 'demo.html', {
      selector: 'main > button.cta',
      tag: 'button',
      text: '  Get   started  ',
    }),
    '`docs/demo.html` (`main > button.cta`) "Get started"',
  );
  assert.equal(
    formatPickedElement('/repo/docs/demo.html', '/repo', 'demo.html', {
      selector: '#hero',
      tag: 'section',
      text: '',
    }),
    '`docs/demo.html` (`#hero`)',
  );
  assert.equal(parseInspectPick(null), null);
  assert.deepEqual(parseInspectPick({ selector: '#a', tag: 'div', text: 'hi' }), {
    selector: '#a',
    tag: 'div',
    text: 'hi',
  });
  const injected = injectInspectShim('<html><head><title>x</title></head><body></body></html>');
  assert.match(injected, /<head><script>.*overlordInspectPick.*<\/script><title>/);
  const at = (html: string): string => injectInspectShim(html).split('<script>(()')[0]!;
  assert.equal(at('<body>İstanbul<header><h1>'), '');
  assert.equal(
    at('<!-- <head> -->\n<!DOCTYPE html><html lang="a>b"><body>'),
    '<!-- <head> -->\n<!DOCTYPE html><html lang="a>b">',
  );
  assert.equal(at('<HEAD data-x="a>b"><title>'), '<HEAD data-x="a>b">');
  assert.equal(at('<header>'), '');
  assert.equal(at('<head title="open'), '');
});

test('code editor language loader covers shell, config, diff, and major source files', async () => {
  for (const path of [
    'scripts/deploy.sh',
    'setup.bash',
    '.zshrc.zsh',
    'Cargo.toml',
    'App.swift',
    'Main.kt',
    'changes.diff',
    'Dockerfile',
    'Dockerfile.prod',
    'service.conf',
  ]) {
    assert.equal((await loadLanguage(path)).length, 1, `expected language for ${path}`);
  }
  assert.equal((await loadLanguage('notes.unknownext')).length, 0);
});

test('markdownElementSelector prefixes elements with their nearest heading section', () => {
  interface FakeEl {
    tagName: string;
    textContent: string;
    classList: { contains: (c: string) => boolean };
    parentElement: FakeEl | null;
    previousElementSibling: FakeEl | null;
    children: FakeEl[];
  }
  const make = (tag: string, textContent = '', classes: string[] = []): FakeEl => ({
    tagName: tag.toUpperCase(),
    textContent,
    classList: { contains: (c: string) => classes.includes(c) },
    parentElement: null,
    previousElementSibling: null,
    children: [],
  });
  const append = (parent: FakeEl, child: FakeEl): FakeEl => {
    child.parentElement = parent;
    child.previousElementSibling = parent.children.at(-1) ?? null;
    parent.children.push(child);
    return child;
  };

  const article = make('article');
  const h2 = append(article, make('h2', 'Core invariants'));
  const ul = append(article, make('ul'));
  append(ul, make('li', 'First'));
  const li2 = append(ul, make('li', 'Second'));
  const tblWrap = append(article, make('div', '', ['table']));
  const table = append(tblWrap, make('table'));
  const tbody = append(table, make('tbody'));
  const tr = append(tbody, make('tr'));
  const td = append(tr, make('td', 'cell'));

  assert.equal(markdownElementSelector(h2 as unknown as Element, article as unknown as Element), '## Core invariants');
  assert.equal(
    markdownElementSelector(li2 as unknown as Element, article as unknown as Element),
    '## Core invariants > ul > li:nth-of-type(2)',
  );
  assert.equal(
    markdownElementSelector(td as unknown as Element, article as unknown as Element),
    '## Core invariants > table > tbody > tr > td',
  );
});

test('a labelled formula can be drawn again', async () => {
  for (let time = 0; time < 2; time++) {
    const svg = await renderMathSvg(String.raw`E = mc^2 \label{eq:energy}`, true);
    assert.doesNotMatch(svg, /merror|multiply defined/);
  }
});

test('a bracket or dollar that opens no formula leaves the rest of the document alone', () => {
  const kinds = (source: string): string =>
    parseMarkdown(source)
      .map((block) => block.t)
      .join();
  assert.equal(kinds('\\[breaking\\] Removed foo.\n\n# Next\n\ntext'), 'p,heading,p');
  assert.equal(kinds('\\[1] Berger\n\n# Next'), 'p,heading');
  assert.equal(kinds('$$ is the pid.\n\n# Next'), 'p,heading');
  assert.equal(kinds('\\[\na\n\\]\n\nb'), 'math,p');
  assert.equal(kinds('$$a$$'), 'math');
  assert.doesNotMatch(JSON.stringify(parseMarkdown('use $HOME/bin:$PATH here')), /math/);
  assert.equal(JSON.stringify(parseMarkdown('the $k$th and the $n$th item')).match(/"math"/g)?.length, 2);
  const began = performance.now();
  parseMarkdown('\\[ x\n\n'.repeat(20_000));
  assert.ok(performance.now() - began < 1000, 'each looks for its end once at most');
});

test('a table may follow a line of text, and a long changelog is still a document', () => {
  const table = parseMarkdown('Results:\n| a | b |\n|---|---|\n| 1 | 2 |');
  assert.deepEqual(
    table.map((block) => block.t),
    ['p', 'table'],
  );
  const entry = '## 1.2.3\n\n- Fixed `a` in [#1](https://x.test/1) by **b**\n- Added `c`\n\n';
  assert.ok(parseMarkdown(entry.repeat(1000)).length > 1000);
});

test('many formulas leave the page time to answer', async () => {
  await renderMathSvg('x', false);
  let last = performance.now();
  let longest = 0;
  const clock = setInterval(() => {
    longest = Math.max(longest, performance.now() - last);
    last = performance.now();
  }, 1);
  const began = last;
  await Promise.all(Array.from({ length: 200 }, (_, i) => renderMathSvg(`\\frac{a_i^2}{\\sqrt{c_i}}+${i}`, true)));
  const total = performance.now() - began;
  clearInterval(clock);
  assert.ok(longest < total / 2, `${longest} of ${total} ms`);
});

test('a list goes on after several blank lines, in its code and between its items', () => {
  const doc = '- step:\n\n  ```py\n  a = 1\n\n\n  b = 2\n  ```\n\n\n- next\n\n# After';
  const [list, after, ...more] = parseMarkdown(doc);
  assert.equal(list?.t === 'list' && list.items.length, 2);
  const code = list?.t === 'list' ? list.items[0]!.c.at(-1) : undefined;
  assert.deepEqual(code, { t: 'code', lang: 'py', v: 'a = 1\n\n\nb = 2' });
  assert.equal(after?.t, 'heading');
  assert.deepEqual(more, []);
});

test('tabs nest a list as deep as spaces do, and stay in its code', () => {
  assert.equal(md('- a\n\t- b\n\t\t- c'), md('- a\n    - b\n        - c'));
  const [list] = parseMarkdown('- a\n\n\t```\n\tif x {\n\t\ty\n\t```');
  const code = list?.t === 'list' ? list.items[0]!.c.at(-1) : undefined;
  assert.equal(code?.t === 'code' && code.v.split('\n')[1]?.trim(), 'y');
  assert.match(code?.t === 'code' ? code.v : '', /if x \{\n\s+y/);
});

test('an address keeps the bracket that belongs to it', () => {
  const link = (source: string): string => {
    const found = parseInline(source).find((node) => node.t === 'link');
    return found?.t === 'link' ? found.href : '';
  };
  assert.equal(link('see https://x.org/Rust_(language).'), 'https://x.org/Rust_(language)');
  assert.equal(link('(see https://x.org/Rust)'), 'https://x.org/Rust');
});

test('variables of a shell are no formula', () => {
  for (const source of ['${dir}/${name}.log', '$a/$b', '$dir/$sub'])
    assert.doesNotMatch(JSON.stringify(parseInline(source)), /"math"/, source);
  for (const source of ['the $i$th of $x$', 'an $m$x$n$ matrix', '$n$by$m$'])
    assert.equal(JSON.stringify(parseInline(source)).match(/"math"/g)?.length, 2, source);
});

test('quoted addresses in a list are links of their own', () => {
  const found = parseInline("['https://x.example/a','https://x.example/b']");
  const links = found.flatMap((node) => (node.t === 'link' ? [node.href] : []));
  assert.deepEqual(links, ['https://x.example/a', 'https://x.example/b']);
});

test('an address in Markdown goes on in any script, and ends where a sentence does', () => {
  const linked = (source: string): string[] =>
    parseInline(source).flatMap((node) => (node.t === 'link' ? [inline(node.c)] : []));
  assert.deepEqual(linked('see https://ko.wikipedia.org/wiki/대한민국 now'), [
    'https://ko.wikipedia.org/wiki/대한민국',
  ]);
  assert.deepEqual(linked('https://example.com에서 봅니다'), ['https://example.com']);
  assert.deepEqual(linked('**https://example.com/a**, ~~http://m5m:8787/b~~'), []);
});

test('emphasis inside emphasis may end together with it', () => {
  const em = (...c: Inline[]): Inline => ({ t: 'em', c }),
    strong = (...c: Inline[]): Inline => ({ t: 'strong', c }),
    word = (v: string): Inline => ({ t: 'text', v });
  assert.deepEqual(parseInline('**bold *italic***'), [strong(word('bold '), em(word('italic')))]);
  assert.deepEqual(parseInline('*em **strong***'), [em(word('em '), strong(word('strong')))]);
  assert.deepEqual(parseInline('**2 * 3** and ***both***'), [
    strong(word('2 * 3')),
    word(' and '),
    strong(em(word('both'))),
  ]);
});
