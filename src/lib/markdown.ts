// The little Markdown that docs/How_dialedin_works.md is written in: headings,
// paragraphs, bold, italic, links, and a backslash in front of a character
// that would otherwise mean something. The words come out as they are written.

export interface Span {
  text: string;
  bold?: boolean;
  italic?: boolean;
  url?: string;
}

export interface Block {
  /** 0 for a paragraph, 1 and up for a heading. */
  level: number;
  spans: Span[];
}

const MARKS: [RegExp, Omit<Span, "text">][] = [
  [/^\*\*(.+?)\*\*/, { bold: true }],
  [/^\*(.+?)\*/, { italic: true }],
];
const LINK = /^\[([^\]]+)\]\(([^)\s]+)\)/;

function spans(text: string, style: Omit<Span, "text"> = {}): Span[] {
  const out: Span[] = [];
  let plain = "";
  const flush = () => {
    if (plain) out.push({ ...style, text: plain });
    plain = "";
  };
  for (let i = 0; i < text.length; ) {
    const rest = text.slice(i);
    const link = LINK.exec(rest);
    const mark = MARKS.find(([re]) => re.test(rest));
    if (rest[0] === "\\" && rest.length > 1) {
      plain += rest[1];
      i += 2;
    } else if (link) {
      flush();
      out.push(...spans(link[1], { ...style, url: link[2] }));
      i += link[0].length;
    } else if (mark) {
      const [whole, inner] = mark[0].exec(rest)!;
      flush();
      out.push(...spans(inner, { ...style, ...mark[1] }));
      i += whole.length;
    } else {
      plain += rest[0];
      i += 1;
    }
  }
  flush();
  return out;
}

export function parse(markdown: string): Block[] {
  const blocks: Block[] = [];
  let lines: string[] = [];
  const flush = () => {
    if (lines.length) blocks.push({ level: 0, spans: spans(lines.join(" ")) });
    lines = [];
  };
  for (const raw of markdown.split("\n")) {
    const line = raw.trim();
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      flush();
      blocks.push({ level: heading[1].length, spans: spans(heading[2]) });
    } else if (line) {
      lines.push(line);
    } else {
      flush();
    }
  }
  flush();
  return blocks;
}
