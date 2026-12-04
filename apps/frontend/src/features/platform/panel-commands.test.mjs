import assert from "node:assert/strict";
import test from "node:test";
import {commandCatalog} from "../../../../../packages/ui-react/src/commands/catalog.generated.ts";
import {panelCommands} from "./panel-commands.ts";

test("only mounted contributions own workspace commands; GIS bindings are stable", () => {
  const absent = panelCommands([]);
  assert.equal(absent.get("cad"), undefined);
  assert.equal(absent.get("attributes"), "view.attributes");
  const ids = ["processing","cad","scene3d","plugins","arbitrary","land-asset"];
  const bindings = panelCommands(ids);
  assert.equal(bindings.get("arbitrary"), undefined);
  assert.equal(bindings.get("land-asset"), undefined);
  assert.equal(bindings.get("scene3d"), "workspace.3d");
  assert.equal(bindings.get("processing"), "workspace.processing");
  assert.equal(bindings.get("plugins"), "workspace.plugins");
  for (const command of bindings.values()) {
    assert.ok(commandCatalog.some(c => c.id === command && c.platforms.includes("web")));
  }
});

test("a command has only one destination when panel names overlap", () => {
  const aliases = panelCommands(["3d","scene3d","cad","opencad-studio"]);
  assert.equal([...aliases.values()].filter(id => id === "workspace.3d").length, 1);
  assert.equal([...aliases.values()].filter(id => id === "workspace.cad").length, 1);
});
