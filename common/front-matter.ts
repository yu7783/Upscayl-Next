/**
 * Reads the few "key: value" lines at the top of the news file. The file comes
 * from the network, so nothing in it is ever evaluated: gray-matter, used
 * before, runs a "---js" block as code.
 */
export type NewsDocument = {
  data: { [key: string]: string | number | boolean };
  content: string;
};

// Only a bare "---": a block that names a language is plain text.
const FRONT_MATTER = /^\uFEFF?---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/;

const toValue = (text: string): string | number | boolean => {
  const quoted = /^(["'])(.*)\1$/.exec(text);
  if (quoted) return quoted[2];
  if (text === "true") return true;
  if (text === "false") return false;
  return /^-?\d+(\.\d+)?$/.test(text) ? Number(text) : text;
};

export function parseFrontMatter(source: string): NewsDocument {
  const match = FRONT_MATTER.exec(source);
  if (!match) return { data: {}, content: source };

  const data: NewsDocument["data"] = {};
  for (const line of match[1].split(/\r?\n/)) {
    const entry = /^([A-Za-z_]\w*):[ \t]*(.*?)[ \t]*$/.exec(line);
    if (entry && entry[2]) data[entry[1]] = toValue(entry[2]);
  }
  return { data, content: source.slice(match[0].length) };
}
