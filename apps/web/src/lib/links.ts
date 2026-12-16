export type Link = { start: number; end: number; href: string };

const URL_RE = /(?<![A-Za-z0-9])https?:\/\/[^\s<>"“”]+/gi;

/** Punctuation that ends a sentence, not a link. */
const ENDING = ".,;:!?'*_";
const BRACKETS: Record<string, string> = { ")": "(", "]": "[", "}": "{" };

const count = (text: string, char: string) => text.split(char).length - 1;

/** The http and https links in `text`, by position. The Android app's `findLinks`. */
export function findLinks(text: string): Link[] {
  const links: Link[] = [];
  for (const m of text.matchAll(URL_RE)) {
    let url = m[0];
    while (url !== "") {
      const last = url[url.length - 1];
      const opening = BRACKETS[last];
      // A closing bracket belongs to the link only if it was opened in it.
      if (opening === undefined ? !ENDING.includes(last) : count(url, last) <= count(url, opening)) break;
      url = url.slice(0, -1);
    }
    try {
      links.push({ start: m.index, end: m.index + url.length, href: new URL(url).href });
    } catch {
      // No host, or not a URL after all.
    }
  }
  return links;
}
