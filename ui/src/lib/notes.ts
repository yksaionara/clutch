// Release notes: the small part of Markdown the changelog uses, for the newest version only.
export interface NoteLine {
  kind: "head" | "item" | "text";
  text: string;
}

export function parseNotes(md: string): NoteLine[] {
  const out: NoteLine[] = [];
  for (const raw of md.split(/\r?\n/)) {
    const line = raw.trim();
    if (/^# /.test(line)) {
      if (out.length) break; // the next, older version
      continue; // the title repeats the version number
    }
    if (!line) continue;
    const plain = line.replace(/^(#+|[-*])\s+/, "").replace(/\*\*|`/g, "");
    const kind = /^#+\s/.test(line) || /^\*\*[^*]+\*\*$/.test(line) ? "head" : /^[-*]\s/.test(line) ? "item" : "text";
    out.push({ kind, text: plain });
  }
  return out;
}
