"use strict";

/**
 * Compatibility bridge for `domutils` v4 with legacy CommonJS consumers
 * (`cheerio-select@2`, `css-select@5`, `renderkid@3`).
 *
 * `domutils@4.0.0` removed the `domhandler` node-predicate re-exports (`isTag`,
 * `isCDATA`, `isText`, `isComment`, `isDirective`, `isDocument`, `hasChildren`).
 * Until upstream `cheerio` / `cheerio-select` ship native `domutils@4` support,
 * this preload restores those 7 predicates when CommonJS modules `require("domutils")`
 * while keeping the genuine patched `domutils@4.1.x` implementation installed.
 */

const Module = require("node:module");

const compatExports = {
  isTag: (node) =>
    node.type === "tag" || node.type === "script" || node.type === "style",
  isCDATA: (node) => node.type === "cdata",
  isText: (node) => node.type === "text",
  isComment: (node) => node.type === "comment",
  isDirective: (node) => node.type === "directive",
  isDocument: (node) => node.type === "root",
  hasChildren: (node) => Object.prototype.hasOwnProperty.call(node, "children"),
};

const wrappedCache = new WeakMap();
const originalLoad = Module._load;

Module._load = function patchedLoad(request, parent, isMain) {
  const loaded = originalLoad.apply(this, arguments);
  if (
    request === "domutils" &&
    loaded &&
    typeof loaded === "object" &&
    typeof loaded.isTag !== "function"
  ) {
    let wrapped = wrappedCache.get(loaded);
    if (!wrapped) {
      wrapped = Object.assign({ __esModule: true }, loaded, compatExports);
      wrappedCache.set(loaded, wrapped);
    }
    return wrapped;
  }
  return loaded;
};
