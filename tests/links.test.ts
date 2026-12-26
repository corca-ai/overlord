import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { cellWidth, graphemes } from '../web/src/ansi';
import {
  fileClass,
  filePath,
  findLinks,
  hyperlinkRows,
  hyperlinkSpans,
  linkAt,
  previewable,
  sameLink,
  textLinks,
  webUrl,
} from '../web/src/links';
import type { ScreenRow } from '../web/src/links';

// A screen row as the terminal lays it out: wide characters take two columns.
const row = (text: string, width: number): ScreenRow => {
  const cols: number[] = [];
  let col = 0,
    chars = '';
  for (const g of graphemes(text)) {
    chars += g;
    cols.push(col);
    col += cellWidth(g);
  }
  for (; col < width; col++) {
    chars += ' ';
    cols.push(col);
  }
  return { text: chars, cols };
};
const screen = (width: number, ...lines: string[]): ScreenRow[] => lines.map((line) => row(line, width));
const urls = (width: number, ...lines: string[]): string[] =>
  textLinks(screen(width, ...lines), width)
    .filter((l) => l.kind === 'web')
    .map((l) => l.url);
const paths = (width: number, ...lines: string[]): string[] =>
  textLinks(screen(width, ...lines), width)
    .filter((l) => l.kind === 'file')
    .map((l) => l.url);

test('URLs are read without the punctuation and brackets of the sentence around them', () => {
  assert.deepEqual(urls(80, 'see https://example.com/a/b?c=1&d=2#frag for more'), [
    'https://example.com/a/b?c=1&d=2#frag',
  ]);
  assert.deepEqual(urls(80, 'Done (https://example.com/pull/12).'), ['https://example.com/pull/12']);
  assert.deepEqual(urls(80, '[docs](https://example.com/x), **https://example.com/y**'), [
    'https://example.com/x',
    'https://example.com/y',
  ]);
  assert.deepEqual(urls(80, 'https://en.wikipedia.org/wiki/Rust_(programming_language)!'), [
    'https://en.wikipedia.org/wiki/Rust_(programming_language)',
  ]);
  assert.deepEqual(urls(80, 'http://[::1]:8080/a, "https://example.com/q", <https://example.com/r>'), [
    'http://[::1]:8080/a',
    'https://example.com/q',
    'https://example.com/r',
  ]);
  assert.deepEqual(
    urls(80, '│ https://example.com/boxed │'),
    ['https://example.com/boxed'],
    'a box border ends the URL',
  );
  assert.deepEqual(
    urls(80, '머지했습니다(https://example.com/한글)을 확인'),
    ['https://example.com/한글'],
    'Korean characters inside a URL are kept without swallowing closing brackets',
  );
  assert.deepEqual(urls(80, '참고 https://ko.wikipedia.org/wiki/러스트_(프로그래밍_언어)?q=한글#개요.'), [
    'https://ko.wikipedia.org/wiki/러스트_(프로그래밍_언어)?q=한글#개요',
  ]);
  assert.deepEqual(
    urls(80, '우선 http://m5m:8787에서 재생하고 https://example.com을 확인'),
    ['http://m5m:8787', 'https://example.com'],
    'Korean particles after a host or port terminate the authority without breaking URL parsing',
  );
  assert.deepEqual(
    urls(80, 'https:// http://. ftp://example.com file:///etc/passwd javascript:alert(1) example.com'),
    [],
  );
});

test('link columns follow the terminal cells, wide characters included', () => {
  const [link] = textLinks(screen(60, '한글 주소 https://example.com/x 끝'), 60);
  assert.deepEqual(link, { kind: 'web', url: 'https://example.com/x', spans: [{ row: 0, from: 10, to: 31 }] });
});

test('a URL wrapped by the terminal continues on the next row; an indented or shorter row does not', () => {
  const wrapped = textLinks(screen(30, 'go: https://example.com/a/very', '/long/path?x=1 and more', 'unrelated'), 30);
  assert.deepEqual(wrapped, [
    {
      kind: 'web',
      url: 'https://example.com/a/very/long/path?x=1',
      spans: [
        { row: 0, from: 4, to: 30 },
        { row: 1, from: 0, to: 14 },
      ],
    },
  ]);
  assert.deepEqual(urls(30, 'go: https://example.com/a/very', '  indented continuation'), [
    'https://example.com/a/very',
  ]);
  assert.deepEqual(
    urls(30, 'go: https://example.com/a', 'next line'),
    ['https://example.com/a'],
    'the row was not full',
  );
  assert.deepEqual(urls(20, 'https://example.com/', 'aaaaaaaaaaaaaaaaaaaa', 'bbbbbbbbbbbbbbbbbbbb', 'c'), [
    'https://example.com/aaaaaaaaaaaaaaaaaaaabbbbbbbbbbbbbbbbbbbbc',
  ]);
});

test('indented, bullet, boxed, and wide-char wrapped URLs and paths join cleanly', () => {
  const indented = textLinks(screen(40, '  https://example.com/very/long/path/t  ', '  o/report.html and done'), 40);
  assert.deepEqual(indented, [
    {
      kind: 'web',
      url: 'https://example.com/very/long/path/to/report.html',
      spans: [
        { row: 0, from: 2, to: 38 },
        { row: 1, from: 2, to: 15 },
      ],
    },
  ]);

  const bullet = textLinks(screen(40, '• https://example.com/very/long/path/t  ', '  o/page.html'), 40);
  assert.deepEqual(bullet, [
    {
      kind: 'web',
      url: 'https://example.com/very/long/path/to/page.html',
      spans: [
        { row: 0, from: 2, to: 38 },
        { row: 1, from: 2, to: 13 },
      ],
    },
  ]);

  const boxed = textLinks(
    screen(
      36,
      '│ /work/repo/prv/overlord/web/src/ │',
      '│ components/VirtualKeyboard.svelt │',
      '│ e                                │',
    ),
    36,
  );
  assert.deepEqual(boxed, [
    {
      kind: 'file',
      url: '/work/repo/prv/overlord/web/src/components/VirtualKeyboard.svelte',
      source: true,
      spans: [
        { row: 0, from: 2, to: 34 },
        { row: 1, from: 2, to: 34 },
        { row: 2, from: 2, to: 3 },
      ],
    },
  ]);

  assert.deepEqual(
    urls(30, 'https://example.com/a/very/lo ', '한글/path'),
    ['https://example.com/a/very/lo한글/path'],
    'wide character wrapped from column width - 1',
  );

  assert.deepEqual(
    urls(40, '  https://example.com/very/long/first1  ', '  https://example.com/second'),
    ['https://example.com/very/long/first1', 'https://example.com/second'],
    'two separate indented URLs never merge',
  );
});

test('OSC 8 hyperlinks are split out of the ANSI text of each row', () => {
  const ST = '\x1b\\',
    open = (url: string, id = ''): string => `\x1b]8;${id};${url}${ST}`,
    close = `\x1b]8;;${ST}`;
  const rows = hyperlinkRows(
    [
      `\x1b[1m• \x1b[0m${open('https://example.com/pull/7')}PR \x1b[4m#7\x1b[0m${close} (${open('https://example.com/pull/7')}https://example.com/pull/7${close})을 머지`,
      `plain \x1b[31mred\x1b[0m`,
      `${open('https://a.example/', 'id=x1')}first${open('https://b.example/')}second\x1b]8;;\x07 tail ${open('https://c.example/left-open')}open`,
      `still${close} closed`,
    ].join('\n'),
  );
  assert.deepEqual(rows[0], [
    { url: '', text: '• ' },
    { url: 'https://example.com/pull/7', text: 'PR #7' },
    { url: '', text: ' (' },
    { url: 'https://example.com/pull/7', text: 'https://example.com/pull/7' },
    { url: '', text: ')을 머지' },
  ]);
  assert.deepEqual(rows[1], [{ url: '', text: 'plain red' }]);
  assert.deepEqual(rows[2], [
    { url: 'https://a.example/', text: 'first' },
    { url: 'https://b.example/', text: 'second' },
    { url: '', text: ' tail ' },
    { url: 'https://c.example/left-open', text: 'open' },
  ]);
  assert.deepEqual(
    rows[3],
    [
      { url: 'https://c.example/left-open', text: 'still' },
      { url: '', text: ' closed' },
    ],
    'a link left open carries into the next row',
  );
});

test('hyperlink targets are placed on the cells the terminal marked as linked', () => {
  const segments = [
    { url: '', text: '• ' },
    { url: 'https://example.com/pull/7', text: 'PR #7' },
    { url: '', text: ' (' },
    { url: 'https://example.com/pull/7', text: 'https://example.com/pull/7' },
    { url: '', text: ')' },
  ];
  assert.deepEqual(
    hyperlinkSpans(segments, [
      { row: 3, from: 2, to: 7 },
      { row: 3, from: 9, to: 35 },
    ]),
    [
      { row: 3, from: 2, to: 7, url: 'https://example.com/pull/7' },
      { row: 3, from: 9, to: 35, url: 'https://example.com/pull/7' },
    ],
  );
  // Two links that touch share one marked run: divided by the width of their text.
  assert.deepEqual(
    hyperlinkSpans(
      [
        { url: 'https://a.example/', text: '한글' },
        { url: 'https://b.example/', text: 'bb' },
        { url: '', text: ' x' },
      ],
      [{ row: 0, from: 5, to: 11 }],
    ),
    [
      { row: 0, from: 5, to: 9, url: 'https://a.example/' },
      { row: 0, from: 9, to: 11, url: 'https://b.example/' },
    ],
  );
  // Text and cells that disagree are not guessed at.
  assert.deepEqual(hyperlinkSpans(segments, [{ row: 3, from: 2, to: 7 }]), []);
  assert.deepEqual(hyperlinkSpans([{ url: '', text: 'none' }], [{ row: 0, from: 0, to: 4 }]), []);
});

test('hyperlinks win over URL text in the same cells, wrap across rows, and exclude unsafe targets', () => {
  const rows = screen(
    45,
    'PR #7 (https://example.com/pull/7) and https:',
    '//x.example/wrapped or https://plain.e/z',
    'src/main.rs',
  );
  assert.equal(rows[0]!.text.length, 45); // the first row is exactly full
  const links = findLinks(rows, 45, [
    { row: 0, from: 0, to: 5, url: 'https://example.com/pull/7' },
    { row: 0, from: 7, to: 33, url: 'https://example.com/pull/7?full=1' },
    { row: 2, from: 0, to: 11, url: 'file:///Users/someone/src/main.rs' },
    { row: 2, from: 12, to: 14, url: 'javascript:alert(1)' },
  ]);
  assert.deepEqual(
    links.map((l) => `${l.kind} ${l.url}`),
    [
      'web https://example.com/pull/7',
      'web https://example.com/pull/7?full=1',
      'file /Users/someone/src/main.rs',
      'web https://x.example/wrapped',
      'web https://plain.e/z',
    ],
  );
  const wrapped = findLinks(screen(20, 'a long link text tha', 't wraps'), 20, [
    { row: 0, from: 2, to: 20, url: 'https://w.example/' },
    { row: 1, from: 0, to: 7, url: 'https://w.example/' },
  ]);
  assert.deepEqual(wrapped, [
    {
      kind: 'web',
      url: 'https://w.example/',
      spans: [
        { row: 0, from: 2, to: 20 },
        { row: 1, from: 0, to: 7 },
      ],
    },
  ]);
  assert.equal(webUrl('https://example.com/a b'), 'https://example.com/a b');
  for (const bad of [
    'file:///etc/passwd',
    'javascript:alert(1)',
    'data:text/html,x',
    'mailto:a@example.com',
    'https://',
    'not a url',
    '',
  ])
    assert.equal(webUrl(bad), null, bad);
});

test('a link is found under the pointer exactly, or near a fingertip', () => {
  const links = findLinks(screen(40, 'see https://a.example/x here', '', 'and https://b.example/y'), 40, []);
  const at = (x: number, y: number, slop = 0): string | undefined => linkAt(links, { x, y }, slop)?.url;
  assert.equal(at(4, 0), 'https://a.example/x');
  assert.equal(at(22, 0), 'https://a.example/x');
  assert.equal(at(3, 0), undefined);
  assert.equal(at(23, 0), undefined);
  assert.equal(at(10, 1), undefined);
  assert.equal(at(10, 1, 1), 'https://a.example/x', 'one row off');
  assert.equal(at(2, 0, 1), 'https://a.example/x', 'two columns off');
  assert.equal(at(1, 0, 1), undefined);
  assert.equal(at(27, 0, 1), undefined);
  assert.equal(at(5, 1, 1), 'https://a.example/x', 'nearest of two candidates');
  assert.equal(at(1, 1, 1), undefined);
  // What is known not to be a link cannot hide the one beside it.
  assert.equal(linkAt(links, { x: 5, y: 1 }, 1, (l) => l.url === 'https://a.example/x')?.url, 'https://b.example/y');
  assert.equal(
    linkAt(links, { x: 4, y: 0 }, 0, () => true),
    null,
  );
  assert.ok(sameLink(links[0]!, findLinks(screen(40, 'see https://a.example/x here'), 40, [])[0]!));
  assert.ok(!sameLink(links[0]!, links[1]!));
  assert.ok(sameLink(null, null));
  assert.ok(!sameLink(links[0]!, null));
});

test('paths of images and documents are found as the terminal writes them, and nothing else', () => {
  assert.deepEqual(paths(100, 'Wrote docs/plan.md and ./out/shot-1.PNG, see ~/Desktop/report_v2.pdf.'), [
    'docs/plan.md',
    './out/shot-1.PNG',
    '~/Desktop/report_v2.pdf',
  ]);
  assert.deepEqual(
    paths(100, '⏺ Read(/Users/someone/work/notes.txt) · `README.md` · **index.html**: saved "a+b@2x.jpeg"'),
    ['/Users/someone/work/notes.txt', 'README.md', 'index.html', 'a+b@2x.jpeg'],
  );
  assert.deepEqual(paths(100, 'docs/계획서.md 를 열고 그림.webp 를 확인. out.svg:12:3 --output=chart.gif'), [
    'docs/계획서.md',
    '그림.webp',
    'out.svg',
    'chart.gif',
  ]);
  // Bare extensions, longer names and other kinds of file are not previews.
  assert.deepEqual(
    paths(
      100,
      'notes.md.bak archive.pdf.gz .md /.png a..md plan.mdx md png image/png app.exe key.pem .env Makefile lib.so',
    ),
    [],
  );
  assert.deepEqual(paths(100, 'a sentence ends in plan.md. Another in shot.png, or (fig.gif) and [x.txt].'), [
    'plan.md',
    'shot.png',
    'fig.gif',
    'x.txt',
  ]);
  // A path inside a URL belongs to the URL.
  const mixed = textLinks(screen(100, 'see https://example.com/assets/logo.png and assets/logo.png'), 100);
  assert.deepEqual(
    mixed.map((l) => `${l.kind} ${l.url}`),
    ['web https://example.com/assets/logo.png', 'file assets/logo.png'],
  );
  // Columns follow the cells, with wide characters in the name; a wrapped path continues.
  assert.deepEqual(textLinks(screen(40, '한글 docs/계획.md 끝'), 40), [
    { kind: 'file', url: 'docs/계획.md', spans: [{ row: 0, from: 5, to: 17 }] },
  ]);
  assert.deepEqual(textLinks(screen(20, 'see /tmp/a/very/long', '/path/to/shot.png ok'), 20), [
    {
      kind: 'file',
      url: '/tmp/a/very/long/path/to/shot.png',
      spans: [
        { row: 0, from: 4, to: 20 },
        { row: 1, from: 0, to: 17 },
      ],
    },
  ]);
  for (const yes of ['a.png', '/x/y.JPG', '~/a b.pdf', 'x.htm', 'x.markdown']) assert.ok(previewable(yes), yes);
  for (const no of ['a.exe', 'png', '.png', 'dir/.md', 'a.png/', 'a.pdf.sig', 'a.env']) assert.ok(!previewable(no), no);
});

test('file hyperlinks give the exact path; only previewable ones are kept', () => {
  assert.equal(filePath('file:///Users/someone/My%20Docs/plan%20v2.md'), '/Users/someone/My Docs/plan v2.md');
  assert.equal(filePath('file://host.local/tmp/shot.png'), '/tmp/shot.png');
  for (const other of [
    'file:///Users/someone/bin/tool',
    'file:///tmp/',
    'https://example.com/a.png',
    'not a url',
    'file:///tmp/%E0%A4%A.png',
  ])
    assert.equal(filePath(other), null, other);
  // The link text is a relative path; the hyperlink knows the absolute one.
  const links = findLinks(screen(60, 'Read(docs/plan.md) and src/main.rs, PR #7, shot.png'), 60, [
    { row: 0, from: 5, to: 17, url: 'file:///repo/sub/docs/plan.md' },
    { row: 0, from: 23, to: 34, url: 'file:///repo/src/main.rs' },
    { row: 0, from: 36, to: 41, url: 'https://example.com/pull/7' },
    { row: 0, from: 43, to: 45, url: 'file:///repo/bin/tool' },
  ]);
  assert.deepEqual(
    links.map((l) => `${l.kind} ${l.url} ${l.spans[0]!.from}-${l.spans[0]!.to}${l.source ? ' source' : ''}`),
    [
      'file /repo/sub/docs/plan.md 5-17',
      'file /repo/src/main.rs 23-34 source',
      'web https://example.com/pull/7 36-41',
      'file shot.png 43-51',
    ],
  );
  assert.ok(!sameLink({ kind: 'web', url: 'x.png', spans: [] }, { kind: 'file', url: 'x.png', spans: [] }));
});

test('source files are found with the line they point at, and marked as source', () => {
  const found = textLinks(
    screen(
      120,
      'error at src/main.rs:42:7, see web/src/App.svelte:310 and Cargo.toml, tests/live.py: ok, config.yaml:0 v1.2.go',
    ),
    120,
  ).filter((l) => l.kind === 'file');
  assert.deepEqual(
    found.map((l) => [l.url, l.line, l.source, l.spans[0]!.to - l.spans[0]!.from]),
    [
      ['src/main.rs', 42, true, 16],
      ['web/src/App.svelte', 310, true, 22],
      ['Cargo.toml', undefined, true, 10],
      ['tests/live.py', undefined, true, 13],
      ['config.yaml', undefined, true, 13],
      ['v1.2.go', undefined, true, 7],
    ],
  );
  // The line is part of the link on screen, not of the path; documents carry none of the marks.
  assert.deepEqual(textLinks(screen(40, 'see docs/plan.md:12 now'), 40), [
    { kind: 'file', url: 'docs/plan.md', spans: [{ row: 0, from: 4, to: 19 }], line: 12 },
  ]);
  assert.deepEqual(
    paths(100, 'a.ts b.tsx c.mts d.js e.mjs f.json g.yml h.scss i.css j.exs k.h l.c m.log n.csv o.diff'),
    [
      'a.ts',
      'b.tsx',
      'c.mts',
      'd.js',
      'e.mjs',
      'f.json',
      'g.yml',
      'h.scss',
      'i.css',
      'j.exs',
      'k.h',
      'l.c',
      'm.log',
      'n.csv',
      'o.diff',
    ],
  );
  assert.deepEqual(paths(100, 'time 12:30:45 ratio 3:4 a.rs:x b.rs:12abc c.rs:99999999'), ['a.rs', 'b.rs', 'c.rs']);
  assert.deepEqual(['a.png', 'a.md', 'a.rs', 'x/y.JSON', 'a.exe', 'rs'].map(fileClass), [
    'document',
    'document',
    'source',
    'source',
    null,
    null,
  ]);
  const [a, b] = textLinks(screen(60, 'src/main.rs:1 src/main.rs:2'), 60);
  assert.ok(!sameLink(a!, b!), 'the same file at another line is another link');
});

test('spaced paths keep their complete name, without borrowing surrounding prose', () => {
  assert.deepEqual(paths(120, 'Wrote screens/Shot 1.png and docs/plan.md.'), ['screens/Shot 1.png', 'docs/plan.md']);
  assert.deepEqual(paths(120, 'See "My Docs/plan v2.md", `Shot 1.png` and \'src/my file.rs:42\'.'), [
    'My Docs/plan v2.md',
    'Shot 1.png',
    'src/my file.rs',
  ]);
  assert.deepEqual(paths(120, "The agent's 'My Docs/plan.md' is saved."), ['My Docs/plan.md']);
  assert.deepEqual(paths(120, String.raw`Saved My\ Docs/Shot\ 1.png and src/my\ file.rs:42.`), [
    'My Docs/Shot 1.png',
    'src/my file.rs',
  ]);
  assert.deepEqual(paths(120, 'Wrote ~/My Docs/Shot 1.png; see /tmp/My Docs/plan v2.md.'), [
    '~/My Docs/Shot 1.png',
    '/tmp/My Docs/plan v2.md',
  ]);
  const quoted = textLinks(screen(80, '한글 "My Docs/plan v2.md" 끝'), 80);
  assert.deepEqual(quoted, [{ kind: 'file', url: 'My Docs/plan v2.md', spans: [{ row: 0, from: 6, to: 24 }] }]);
  const source = textLinks(screen(80, String.raw`"src/my file.rs:42:7" src/other\ file.ts:2`), 80);
  assert.deepEqual(
    source.map((l) => [l.url, l.line, l.spans[0]!.to - l.spans[0]!.from]),
    [
      ['src/my file.rs', 42, 19],
      ['src/other file.ts', 2, 20],
    ],
  );
  assert.deepEqual(paths(18, 'see "My Docs/long p', 'lan v2.md" next'), ['My Docs/long plan v2.md']);
  // A web URL still owns its path, including a URL inside quotes.
  assert.deepEqual(paths(120, '"https://example.com/a.png" and "https://example.com/My Docs/b.png"'), []);
  assert.deepEqual(paths(120, 'https://example.com/foo and local.png'), ['local.png']);
  // Words between two paths are not a part of one, nor is a command.
  assert.deepEqual(paths(120, 'Updated src/lib and src/main.rs; see docs/ and README.md'), [
    'src/main.rs',
    'README.md',
  ]);
  assert.deepEqual(paths(120, 'Run `cat src/main.rs` or `npx tsx scripts/a.ts x/b.ts`'), [
    'src/main.rs',
    'scripts/a.ts',
    'x/b.ts',
  ]);
  assert.deepEqual(paths(120, 'app/[id]/page.tsx docs/보고서(최종).md (src/a.ts) f(b.ts) [c.md](d/e.md)'), [
    'app/[id]/page.tsx',
    'docs/보고서(최종).md',
    'src/a.ts',
    'b.ts',
    'c.md',
    'd/e.md',
  ]);
  // Quoted names have explicit boundaries; never fall back to a supported suffix.
  assert.deepEqual(paths(120, '"My Docs/a.png.exe" "not a path" "My Docs/plan.md.bak"'), []);
});

test('file paths followed directly by Korean or CJK particles are still recognized', () => {
  assert.deepEqual(paths(120, '설정을 /Users/alice/td/WORLD.md에 썼어요. 한글문서.md를 보세요.'), [
    '/Users/alice/td/WORLD.md',
    '한글문서.md',
  ]);
  const found = textLinks(screen(80, 'src/main.rs:42에서 오류, notes.md.bak README.mdx'), 80).filter(
    (l) => l.kind === 'file',
  );
  assert.deepEqual(
    found.map((l) => [l.url, l.line]),
    [['src/main.rs', 42]],
  );
});

test('URL schemes are case insensitive, including hosts without a dot', () => {
  assert.deepEqual(urls(80, 'HTTPS://localhost:8000/docs'), ['HTTPS://localhost:8000/docs']);
  assert.deepEqual(paths(80, 'HTTP://example.org/main.rs'), []);
});

// The same cases drive the recent links extractor (src/file_state/tests/links.rs).
const bareUrlCases = JSON.parse(readFileSync(new URL('./bare-urls.json', import.meta.url), 'utf8')) as [
  string,
  string[],
][];

test('a URL keeps an international host whole and ends before the sentence, or is not a link', () => {
  for (const [text, expected] of bareUrlCases) {
    // Every kind: what is not a URL must not turn into a path either.
    const found = textLinks(screen(120, text), 120).map((l) => l.url);
    assert.deepEqual(found, expected, text);
  }
  // An address the terminal will not open (port out of range) offers no path inside it either.
  assert.deepEqual(
    textLinks(screen(120, 'https://a.b:99999/x.md'), 120).map((l) => l.url),
    [],
  );
});

test('recent links use the same Unicode host boundaries as the browser', () => {
  const source = readFileSync(new URL('../src/file_state/url_host.rs', import.meta.url), 'utf8');
  const table = source.slice(
    source.indexOf('const NOT_HOST_TEXT'),
    source.indexOf(');', source.indexOf('const NOT_HOST_TEXT')),
  );
  const excluded = new Uint8Array(0x110000);
  for (const token of [...table.matchAll(/"([^"]*)"/g)]
    .map((m) => m[1])
    .join('')
    .trim()
    .split(/\s+/)) {
    const [start, end = start] = token.split('-').map((s) => Number.parseInt(s, 16));
    excluded.fill(1, start, end! + 1);
  }
  for (let cp = 0x80; cp < excluded.length; cp++) {
    const ch = String.fromCodePoint(cp);
    if (/\p{Cn}/u.test(ch)) continue;
    if (Boolean(excluded[cp]) === /[\p{L}\p{Nd}\p{M}]/u.test(ch)) assert.fail(cp.toString(16));
  }
});

test('a tag before a name, and words of a name, are told from the text around a path', () => {
  assert.deepEqual(paths(120, '[main]README.md'), ['README.md']);
  assert.deepEqual(paths(120, '`code review.md`'), ['code review.md']);
  assert.deepEqual(paths(120, '~/Terms and Conditions.pdf'), ['~/Terms and Conditions.pdf']);
  assert.deepEqual(paths(120, '/usr/bin and docs/plan.md'), ['docs/plan.md']);
  assert.deepEqual(paths(120, '`cat "my notes.md" docs/a.md`'), ['my notes.md', 'docs/a.md']);
});

test('an address ends at the quote or star that also stands before it', () => {
  const [a, b] = ['https://x.example/a', 'https://x.example/b'];
  assert.deepEqual(urls(80, `['${a}','${b}']`), [a, b]);
  assert.deepEqual(urls(80, `'${a}'에서 *${b}*를`), [a, b]);
  assert.deepEqual(urls(80, "https://x.example/it's*b"), ["https://x.example/it's*b"]);
});

test('an address or path that ends at the edge of a wrapped paragraph is whole', () => {
  assert.deepEqual(urls(40, '  See the guide at https://a.example/set', '  before you start it.'), [
    'https://a.example/set',
  ]);
  assert.deepEqual(paths(40, '  The change is in web/src/lib/format.ts', '  and it is tested there.'), [
    'web/src/lib/format.ts',
  ]);
  // Longer than a row, it was cut, whatever its rest looks like.
  assert.deepEqual(urls(40, '  https://a.example/one/two/three/four/fi', '  ve and more'), [
    'https://a.example/one/two/three/four/five',
  ]);
  assert.deepEqual(paths(40, '  at web/src/one/two/three/four/five/six.t', '  sx:12 it fails'), [
    'web/src/one/two/three/four/five/six.tsx',
  ]);
  assert.deepEqual(urls(20, 'https://a.example/xy', 'https://b.example/zz'), [
    'https://a.example/xy',
    'https://b.example/zz',
  ]);
});

test('what an agent says goes on below its first word, not below its mark', () => {
  const url = 'https://github.com/anthropics/claude-code/issues/12';
  assert.deepEqual(urls(40, `⏺ ${url.slice(0, 38)}`, `  ${url.slice(38)} is open`), [url]);
  assert.deepEqual(urls(40, `  ⎿  ${url.slice(0, 35)}`, `     ${url.slice(35)} is open`), [url]);
  const page = 'https://example.com/some/long/folder/index.html?tab=1';
  const cut = page.indexOf('tml');
  assert.deepEqual(urls(cut + 2, `  ${page.slice(0, cut)}`, `  ${page.slice(cut)}`), [page]);
});

test('a file name that fills its row is not joined with the sentence that goes on', () => {
  assert.deepEqual(paths(40, '  The change is in web/src/lib/format.ts', '  2 tests cover it.'), [
    'web/src/lib/format.ts',
  ]);
});
