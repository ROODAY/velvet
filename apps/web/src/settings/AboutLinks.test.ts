import { readFileSync } from "node:fs";
import path from "node:path";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AboutLinks } from "./AboutLinks";

const render = (serverVersion: string | null) => renderToStaticMarkup(createElement(AboutLinks, { serverVersion }));
/** The value next to a row label ("Version", "Build", "Server"), or undefined when the row is missing. */
const rowValue = (html: string, label: string) => new RegExp(`>${label}</span><span[^>]*>([^<]*)</span>`).exec(html.replace(/<style[^>]*>[^<]*<\/style>/g, ""))?.[1];
const crateVersion = /^version = "([^"]+)"/m.exec(readFileSync(path.resolve(import.meta.dirname, "../../../../crates/velvet-server/Cargo.toml"), "utf8"))![1];

describe("AboutLinks", () => {
  it("about_section_links_source_and_licenses", () => {
    const html = render(null);
    const link = (text: string) => new RegExp(`<a [^>]*href="([^"]+)"[^>]*>${text}</a>`).exec(html)?.[1];

    expect(link("Source code")).toBe("https://github.com/porplehq/velvet");
    expect(link("A Porple Product")).toBe("https://porple.software");
    expect(html).toContain("Open-source licenses");
    expect(html).toMatch(/href="\/licenses-npm\.txt"/);
    expect(html).toMatch(/href="\/licenses-rust\.txt"/);
  });

  it("about_names_the_app", () => {
    expect(render(null)).toContain("Velvet Tasks");
    expect(render(null)).toContain("© 2026 Porple LLC");
  });

  it("about_shows_version_from_the_server_crate_and_a_build", () => {
    const html = render(null);

    expect(rowValue(html, "Version")).toBe(crateVersion);
    expect(rowValue(html, "Build")).toMatch(/^([0-9a-f]{7}|dev)$/);
    expect(html.indexOf("Version")).toBeLessThan(html.indexOf("Source code"));
  });

  it("about_server_row_only_when_signed_in", () => {
    expect(rowValue(render("0.7.0"), "Server")).toBe("0.7.0");
    expect(render(null)).not.toContain("Server");
  });

  it("about_says_when_the_versions_differ_and_which_to_update", () => {
    expect(render(null)).not.toContain("different versions");
    expect(render(crateVersion)).not.toContain("different versions");
    expect(render("0.0.1")).toContain("The server needs an update");
    expect(render("999.0.0")).toContain("Reload this page");
  });
});
