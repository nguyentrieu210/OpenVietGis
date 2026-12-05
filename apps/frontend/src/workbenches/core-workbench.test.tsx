import {renderToString} from "react-dom/server";
import {MemoryRouter} from "react-router-dom";
import {describe, expect, it} from "vitest";
import {CoreWorkbench} from "../CoreWorkbench";

describe("embedded GIS tools", () => {
  const catalog = <CoreWorkbench tool="spatial" org="test-org" pid="test-project" close={()=>{}}/>;

  it("opens the project catalog under the application's existing router", () => {
    const html = renderToString(<MemoryRouter initialEntries={["/app"]}>{catalog}</MemoryRouter>);
    expect(html).toContain("Nguồn dữ liệu");
    expect(html).toContain("Lớp trong dự án");
  });

  it("renders the same tool when the workbench is embedded without browser routing", () => {
    expect(renderToString(catalog)).toContain("Lớp trong dự án");
  });
});
