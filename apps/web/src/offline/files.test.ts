import { expect, it } from "vitest";
import { offlineFiles } from "./files";

it("the stored files are the app's own, without the old fonts and the strength meter", () => {
  expect(
    offlineFiles([
      "index.html",
      "licenses-npm.txt",
      "assets/worker-A.js",
      "assets/index-A.js",
      "assets/index-A.css",
      "assets/velvet_wasm_bg-A.wasm",
      "assets/velvet_strength-A.js",
      "assets/velvet_strength_bg-A.wasm",
      "assets/roboto-latin-400-normal-A.woff",
      "assets/roboto-latin-400-normal-A.woff2",
    ]),
  ).toEqual(["/assets/index-A.css", "/assets/index-A.js", "/assets/roboto-latin-400-normal-A.woff2", "/assets/velvet_wasm_bg-A.wasm", "/assets/worker-A.js"]);
});
