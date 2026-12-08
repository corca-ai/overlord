#!/usr/bin/env tsx
// Enforces Sonar-style cognitive complexity <= MAX (default 12) for TypeScript & Svelte <script> blocks.
import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';

const MAX = Number(process.env['COGNITIVE_MAX'] ?? 12);
const ROOTS = process.argv.slice(2).length ? process.argv.slice(2) : ['web/src'];

function collectFiles(target: string, out: string[]): void {
  const stat = fs.statSync(target);
  if (stat.isFile()) {
    if (target.endsWith('.ts') || target.endsWith('.svelte')) out.push(target);
    return;
  }
  for (const entry of fs.readdirSync(target, { withFileTypes: true })) {
    if (entry.name === 'node_modules' || entry.name === 'dist' || entry.name === 'vendor') continue;
    collectFiles(path.join(target, entry.name), out);
  }
}

function extractSvelteScript(source: string): { code: string; lineOffset: number } | null {
  const match = /<script\b[^>]*>([\s\S]*?)<\/script>/.exec(source);
  if (!match) return null;
  const before = source.slice(0, match.index + match[0].indexOf('>') + 1);
  const lineOffset = before.split('\n').length - 1;
  return { code: match[1] ?? '', lineOffset };
}

function isFunctionLike(node: ts.Node): node is ts.FunctionLikeDeclaration {
  return (
    ts.isFunctionDeclaration(node) ||
    ts.isMethodDeclaration(node) ||
    ts.isFunctionExpression(node) ||
    ts.isArrowFunction(node) ||
    ts.isGetAccessorDeclaration(node) ||
    ts.isSetAccessorDeclaration(node) ||
    ts.isConstructorDeclaration(node)
  );
}

function fnName(node: ts.FunctionLikeDeclaration, sf: ts.SourceFile): string {
  if ('name' in node && node.name) return node.name.getText(sf);
  const parent = node.parent;
  if (ts.isVariableDeclaration(parent) && ts.isIdentifier(parent.name)) return parent.name.text;
  if (ts.isPropertyAssignment(parent)) return parent.name.getText(sf);
  return '<anonymous>';
}

function isLogicalOp(kind: ts.SyntaxKind): boolean {
  return (
    kind === ts.SyntaxKind.AmpersandAmpersandToken ||
    kind === ts.SyntaxKind.BarBarToken ||
    kind === ts.SyntaxKind.QuestionQuestionToken
  );
}

function cognitiveComplexity(root: ts.FunctionLikeDeclaration): number {
  let score = 0;

  function countLogical(expr: ts.Expression, prevOp: ts.SyntaxKind | null): void {
    if (ts.isParenthesizedExpression(expr)) {
      countLogical(expr.expression, prevOp);
      return;
    }
    if (ts.isBinaryExpression(expr) && isLogicalOp(expr.operatorToken.kind)) {
      const op = expr.operatorToken.kind;
      countLogical(expr.left, op);
      if (prevOp !== op) score += 1;
      countLogical(expr.right, op);
      return;
    }
    visit(expr, currentNesting);
  }

  let currentNesting = 0;

  function visit(node: ts.Node, nesting: number): void {
    const prevNesting = currentNesting;
    currentNesting = nesting;

    // Nested functions increase nesting for their own body but are scored separately.
    if (node !== root && isFunctionLike(node)) {
      currentNesting = prevNesting;
      return;
    }

    if (ts.isIfStatement(node)) {
      const isElseIf = ts.isIfStatement(node.parent) && node.parent.elseStatement === node;
      score += isElseIf ? 1 : 1 + nesting;
      visit(node.expression, nesting);
      visit(node.thenStatement, isElseIf ? nesting : nesting + 1);
      if (node.elseStatement) {
        if (ts.isIfStatement(node.elseStatement)) {
          visit(node.elseStatement, isElseIf ? nesting : nesting + 1);
        } else {
          score += 1;
          visit(node.elseStatement, isElseIf ? nesting : nesting + 1);
        }
      }
      currentNesting = prevNesting;
      return;
    }

    if (
      ts.isForStatement(node) ||
      ts.isForInStatement(node) ||
      ts.isForOfStatement(node) ||
      ts.isWhileStatement(node) ||
      ts.isDoStatement(node) ||
      ts.isSwitchStatement(node) ||
      ts.isCatchClause(node)
    ) {
      score += 1 + nesting;
      ts.forEachChild(node, (child) => visit(child, nesting + 1));
      currentNesting = prevNesting;
      return;
    }

    if (ts.isConditionalExpression(node)) {
      score += 1 + nesting;
      visit(node.condition, nesting);
      visit(node.whenTrue, nesting + 1);
      visit(node.whenFalse, nesting + 1);
      currentNesting = prevNesting;
      return;
    }

    if ((ts.isBreakStatement(node) || ts.isContinueStatement(node)) && node.label) {
      score += 1;
      currentNesting = prevNesting;
      return;
    }

    if (ts.isBinaryExpression(node) && isLogicalOp(node.operatorToken.kind)) {
      countLogical(node, null);
      currentNesting = prevNesting;
      return;
    }

    ts.forEachChild(node, (child) => visit(child, nesting));
    currentNesting = prevNesting;
  }

  if (root.body) visit(root.body, 0);
  return score;
}

const files: string[] = [];
for (const root of ROOTS) {
  if (fs.existsSync(root)) collectFiles(root, files);
}

const violations: { file: string; line: number; name: string; score: number }[] = [];

for (const file of files.sort()) {
  const raw = fs.readFileSync(file, 'utf8');
  let code = raw;
  let lineOffset = 0;
  if (file.endsWith('.svelte')) {
    const extracted = extractSvelteScript(raw);
    if (!extracted) continue;
    code = extracted.code;
    lineOffset = extracted.lineOffset;
  }
  const sf = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const walk = (node: ts.Node): void => {
    if (isFunctionLike(node) && node.body) {
      const score = cognitiveComplexity(node);
      if (score > MAX) {
        const { line } = sf.getLineAndCharacterOfPosition(node.getStart(sf));
        violations.push({ file, line: line + 1 + lineOffset, name: fnName(node, sf), score });
      }
    }
    ts.forEachChild(node, walk);
  };
  walk(sf);
}

if (violations.length) {
  for (const v of violations) {
    console.error(`${v.file}:${v.line}: ${v.name} has cognitive complexity ${v.score} (max ${MAX})`);
  }
  console.error(`\nFound ${violations.length} function(s) exceeding cognitive complexity ${MAX}.`);
  process.exit(1);
}
