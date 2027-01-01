"use strict";

/**
 * Compatibility preload bridging legacy CommonJS consumers inside Docusaurus
 * (`cheerio-select@2`, `css-select@5`, `renderkid@3`, `@docusaurus/bundler@3`,
 * `html-webpack-plugin@5`) with patched ESM-only security overrides without
 * mutating `node_modules`:
 *
 * 1. `domutils@4.1.x` removed the 7 `domhandler` node-predicate re-exports
 *    (`isTag`, `isCDATA`, `isText`, `isComment`, `isDirective`, `isDocument`,
 *    `hasChildren`) that `cheerio-select@2` and `css-select@5` still read.
 * 2. `html-minifier@5.8.x` (aliased over unpatched `html-minifier-terser`)
 *    only declares `"import"` in `package.json#exports["."]`, so CommonJS
 *    `require("html-minifier-terser")` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`
 *    unless routed to its ESM entry via Node's `require(esm)` support.
 */

const path = require("node:path");
const Module = require("node:module");

const domutilsCompatExports = {
  isTag: (node) =>
    node.type === "tag" || node.type === "script" || node.type === "style",
  isCDATA: (node) => node.type === "cdata",
  isText: (node) => node.type === "text",
  isComment: (node) => node.type === "comment",
  isDirective: (node) => node.type === "directive",
  isDocument: (node) => node.type === "root",
  hasChildren: (node) => Object.prototype.hasOwnProperty.call(node, "children"),
};

const wrappedDomutilsCache = new WeakMap();
const originalLoad = Module._load;

Module._load = function patchedLoad(request, parent, isMain) {
  if (request === "html-minifier-terser") {
    try {
      return originalLoad.apply(this, arguments);
    } catch (err) {
      if (err && err.code === "ERR_PACKAGE_PATH_NOT_EXPORTED") {
        const pkgPath = Module._resolveFilename(
          "html-minifier-terser/package.json",
          parent,
          false,
        );
        const pkg = originalLoad.call(this, pkgPath, parent, false);
        const importEntry =
          pkg && pkg.exports && pkg.exports["."] && pkg.exports["."].import;
        if (typeof importEntry === "string") {
          return originalLoad.call(
            this,
            path.resolve(path.dirname(pkgPath), importEntry),
            parent,
            false,
          );
        }
      }
      throw err;
    }
  }

  const loaded = originalLoad.apply(this, arguments);
  if (
    request === "domutils" &&
    loaded &&
    typeof loaded === "object" &&
    typeof loaded.isTag !== "function"
  ) {
    let wrapped = wrappedDomutilsCache.get(loaded);
    if (!wrapped) {
      wrapped = Object.assign({ __esModule: true }, loaded, domutilsCompatExports);
      wrappedDomutilsCache.set(loaded, wrapped);
    }
    return wrapped;
  }
  return loaded;
};
