import { Fragment, type ReactNode } from "react";

/*
 * A small Markdown renderer for Claude's notes and recaps. It understands headings, paragraphs,
 * nested bullet and numbered lists, task boxes, quotes, rules, code fences and the common inline
 * marks. Everything becomes React elements, so any HTML in the text is shown as plain text.
 */

type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "quote"; text: string }
  | { kind: "rule" }
  | { kind: "code"; text: string }
  | { kind: "list"; list: List };

interface Item {
  text: string;
  task: boolean | null;
  children: List[];
}

interface List {
  ordered: boolean;
  start: number;
  items: Item[];
}

const LIST_ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;

function parseList(lines: string[], from: number): [List, number] {
  // Each open list remembers the indent of its markers, so deeper markers nest under the last item.
  const first = LIST_ITEM.exec(lines[from])!;
  const root: List = { ordered: /\d/.test(first[2]), start: parseInt(first[2]) || 1, items: [] };
  const stack: { indent: number; list: List }[] = [{ indent: first[1].length, list: root }];
  let i = from;
  for (; i < lines.length; i++) {
    const line = lines[i];
    const m = LIST_ITEM.exec(line);
    if (!m) {
      const last = stack[stack.length - 1].list.items.at(-1);
      // An indented line without a marker continues the item above it.
      if (last && line.trim() && /^\s{2,}/.test(line)) {
        last.text += " " + line.trim();
        continue;
      }
      break;
    }
    const indent = m[1].length;
    const ordered = /\d/.test(m[2]);
    while (stack.length > 1 && indent < stack[stack.length - 1].indent) stack.pop();
    let top = stack[stack.length - 1];
    if (indent > top.indent && top.list.items.length) {
      const child: List = { ordered, start: parseInt(m[2]) || 1, items: [] };
      top.list.items[top.list.items.length - 1].children.push(child);
      top = { indent, list: child };
      stack.push(top);
    }
    const task = /^\[( |x|X)\]\s+/.exec(m[3]);
    top.list.items.push({
      text: task ? m[3].slice(task[0].length) : m[3],
      task: task ? task[1] !== " " : null,
      children: [],
    });
  }
  return [root, i];
}

function parseBlocks(source: string): Block[] {
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    if (/^\s*```/.test(line)) {
      const body: string[] = [];
      i++;
      while (i < lines.length && !/^\s*```/.test(lines[i])) body.push(lines[i++]);
      blocks.push({ kind: "code", text: body.join("\n") });
      i++;
      continue;
    }
    const heading = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/.exec(line);
    if (heading) {
      blocks.push({ kind: "heading", level: heading[1].length, text: heading[2] });
      i++;
      continue;
    }
    if (/^\s{0,3}([-*_])(\s*\1){2,}\s*$/.test(line)) {
      blocks.push({ kind: "rule" });
      i++;
      continue;
    }
    if (LIST_ITEM.test(line)) {
      const [list, next] = parseList(lines, i);
      blocks.push({ kind: "list", list });
      i = next;
      continue;
    }
    if (/^\s*>/.test(line)) {
      const body: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) body.push(lines[i++].replace(/^\s*>\s?/, ""));
      blocks.push({ kind: "quote", text: body.join(" ") });
      continue;
    }
    const body: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^\s{0,3}#{1,6}\s/.test(lines[i]) &&
      !LIST_ITEM.test(lines[i]) &&
      !/^\s*(```|>)/.test(lines[i])
    ) {
      body.push(lines[i++].trim());
    }
    blocks.push({ kind: "paragraph", text: body.join(" ") });
  }
  return blocks;
}

// Code first so marks inside backticks stay literal; links keep only their text.
const INLINE =
  /`([^`]+)`|\*\*(.+?)\*\*|__(.+?)__|\*([^*\s](?:[^*]*[^*\s])?)\*|(?<![\p{L}\p{N}])_([^_\s](?:[^_]*[^_\s])?)_(?![\p{L}\p{N}])|\[([^\]]+)\]\([^)\s]*\)/gu;

function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  let key = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const [, code, bold, bold2, em, em2, link] = m;
    if (code !== undefined) out.push(<code key={key++}>{code}</code>);
    else if (bold !== undefined || bold2 !== undefined) out.push(<strong key={key++}>{inline(bold ?? bold2)}</strong>);
    else if (em !== undefined || em2 !== undefined) out.push(<em key={key++}>{inline(em ?? em2)}</em>);
    else out.push(<Fragment key={key++}>{inline(link)}</Fragment>);
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

function ListView({ list }: { list: List }) {
  const items = list.items.map((item, i) => (
    <li key={i} data-task={item.task === null ? undefined : item.task}>
      {item.task !== null && <span className="md-task" aria-hidden />}
      {inline(item.text)}
      {item.children.map((child, j) => (
        <ListView key={j} list={child} />
      ))}
    </li>
  ));
  return list.ordered ? <ol start={list.start}>{items}</ol> : <ul>{items}</ul>;
}

export function Markdown({ source }: { source: string }) {
  return (
    <div className="md">
      {parseBlocks(source).map((b, i) => {
        switch (b.kind) {
          case "heading": {
            // The page already has the h1, so note headings start one level down.
            const Tag = (["h2", "h3", "h4", "h4", "h4", "h4"] as const)[b.level - 1];
            return <Tag key={i}>{inline(b.text)}</Tag>;
          }
          case "paragraph":
            return <p key={i}>{inline(b.text)}</p>;
          case "quote":
            return <blockquote key={i}>{inline(b.text)}</blockquote>;
          case "rule":
            return <hr key={i} />;
          case "code":
            return <pre key={i}>{b.text}</pre>;
          case "list":
            return <ListView key={i} list={b.list} />;
        }
      })}
    </div>
  );
}
