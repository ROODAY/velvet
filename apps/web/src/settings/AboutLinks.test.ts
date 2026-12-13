import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AboutLinks } from "./AboutLinks";

describe("AboutLinks", () => {
  it("about_section_links_source_and_licenses", () => {
    const html = renderToStaticMarkup(createElement(AboutLinks));
    const link = (text: string) => new RegExp(`<a [^>]*href="([^"]+)"[^>]*>${text}</a>`).exec(html)?.[1];

    expect(link("Source code")).toBe("https://github.com/ROODAY/prio");
    expect(html).toContain("Open-source licenses");
    expect(html).toMatch(/href="\/licenses-npm\.txt"/);
    expect(html).toMatch(/href="\/licenses-rust\.txt"/);
  });
});
