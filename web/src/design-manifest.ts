interface Area {
  id: string;
  label: string;
  note?: string;
  span?: 'rest';
}
export interface Chapter {
  id: string;
  title: string;
  note: string;
  /** Set when the chapter is one area that lays out its own figures. */
  section?: 'tokens' | 'primitives' | 'desktop-workspace';
  areas: readonly Area[];
}

// Design Atlas inventory: the page renders it and `npm run check:design` verifies it.
// Each chapter fills whole rows of the three-module grid.
export const CHAPTERS: readonly Chapter[] = [
  {
    id: 'chapter-foundations',
    title: 'Foundations',
    note: 'OKLCH color tokens and the type scale every component draws from. Select a token to copy its variable.',
    section: 'tokens',
    areas: [{ id: 'tokens', label: 'Color and type' }],
  },
  {
    id: 'chapter-primitives',
    title: 'Primitives',
    note: 'Small parts shared across screens: agent icons, host telemetry, quotas, and transient notices.',
    section: 'primitives',
    areas: [{ id: 'primitives', label: 'Icons, telemetry, notices' }],
  },
  {
    id: 'chapter-workspace',
    title: 'Desktop workspace',
    note: 'Pane list, terminal, and file panel side by side. The sidebar has three widths.',
    section: 'desktop-workspace',
    areas: [{ id: 'desktop-workspace', label: 'Sidebar and panel' }],
  },
  {
    id: 'chapter-mobile',
    title: 'Mobile screens',
    note: 'The main phone surfaces, shown at their true 390px width.',
    areas: [
      { id: 'dashboard-mobile', label: 'Dashboard', note: 'Quotas, hosts, and panes' },
      { id: 'keyboard-arc', label: 'Keyboard and arc menu' },
      { id: 'settings-modal', label: 'Settings', note: 'Full-screen sheet' },
    ],
  },
  {
    id: 'chapter-previews',
    title: 'File previews',
    note: 'One drawer, three renderers. The toolbar adapts to the type of file that is open.',
    areas: [
      { id: 'html-preview', label: 'HTML', note: 'Sandboxed page with element picker (⌘⇧I)' },
      { id: 'markdown-preview', label: 'Markdown', note: 'MathJax and tables' },
      { id: 'code-editor', label: 'Code', note: 'CodeMirror 6 editor' },
    ],
  },
  {
    id: 'chapter-dialogs',
    title: 'Dialogs',
    note: 'Modal surfaces. Settings gains a section index when there is room for it.',
    areas: [
      { id: 'create-modal', label: 'Create terminal', note: 'New pane or window on a host' },
      { id: 'settings-desktop', label: 'Settings, desktop', note: 'Two-column dialog, 760px', span: 'rest' },
    ],
  },
];
