import {ReadLifetime} from "../../../frontend/src/platform/read-lifecycle";
import {useEffect, useState} from "react";
import {desktop} from "../../../frontend/src/platform/desktop";

// Each entry is the last FID returned before that page. Keep the cursors bound
// to the filter and storage generation that produced them.
export function useLocalAttributePage(handle: string) {
  const [query, setQuery] = useState("");
  const [request, setRequest] = useState({after: ["0"], generation: ""});
  const [receipt, setReceipt] = useState<{
    handle: string;
    request: typeof request;
    page?: Awaited<ReturnType<typeof desktop.attributes>>;
    error?: string;
  }>();
  const current = receipt?.handle === handle && receipt.request === request ? receipt : undefined;
  const page = current?.page;
  function firstPage() {
    setRequest({after: ["0"], generation: ""});
  }
  useEffect(() => {
    const lifetime=new ReadLifetime();
    async function load() {
      try {
        if (new TextEncoder().encode(query).length > 128) throw Error("Từ khóa vượt quá 128 byte UTF-8.");
        const result = await lifetime.read(()=>desktop.attributes(handle, request.after.at(-1)!, 100, query));
        if (!lifetime.active) return;
        if (request.after.length > 1 && result.generation !== request.generation) {
          firstPage();
        } else {
          setReceipt({handle, request, page: result});
        }
      } catch (error) {
        if (!lifetime.active) return;
        if (request.after.length > 1 && String(error) === "STALE_REVISION") firstPage();
        else setReceipt({handle, request, error: String(error)});
      }
    }
    const timer = window.setTimeout(() => void load(), query && request.after.length === 1 ? 150 : 0);
    return () => {lifetime.close(); window.clearTimeout(timer)};
  }, [handle, request, query]);
  return {
    query,
    changeQuery(value: string) {setQuery(value); firstPage()},
    rows: page?.rows ?? [],
    loading: !current,
    error: current?.error,
    number: request.after.length,
    previous: page && request.after.length > 1 ? () => setRequest({...request, after: request.after.slice(0,-1)}) : undefined,
    next: page?.next ? () => setRequest({...request, after: [...request.after, page.next!], generation: page.generation}) : undefined,
    refresh: firstPage
  };
}
