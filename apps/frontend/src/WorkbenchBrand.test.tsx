import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Brand } from "./WorkbenchBrand";

describe("project navigation from the OpenViet mark", () => {
  it("offers a named native control when the host can open projects", () => {
    const html = renderToStaticMarkup(<Brand onHome={() => {}} />);
    expect(html).toContain('<button type="button"');
    expect(html).toContain('aria-label="Dự án OpenVietGIS"');
    expect(html).not.toContain('<a ');
  });

  it("keeps login, disconnected and other hosts without navigation static", () => {
    const html = renderToStaticMarkup(<Brand />);
    expect(html).not.toContain("<button");
    expect(html).toContain("OpenVietGIS Studio");
  });
});
