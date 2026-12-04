import {useCallback, useEffect, useMemo, useReducer, useRef} from "react";
import type {Project} from "./project-data";

export function useProjectShortcuts(account: string, org: string, projects: Project[], opened?: string) {
  const prefix = "ovg:project-shortcuts:v1:" + account + ":" + org + ":";
  const fallback = useRef(new Map<string, string>());
  const [revision, refresh] = useReducer((value: number) => value + 1, 0);

  const read = useCallback((key: string) => {
    if (fallback.current.has(key)) return fallback.current.get(key);
    try { return localStorage.getItem(key); } catch { return null; }
  }, []);

  const write = useCallback((key: string, value: string) => {
    try {
      if (value) localStorage.setItem(key, value);
      else localStorage.removeItem(key);
      fallback.current.delete(key);
    } catch { fallback.current.set(key, value); }
    refresh();
  }, []);

  useEffect(() => {
    if (opened) write(prefix + "opened:" + opened, String(Date.now()));
  }, [opened, prefix, write]);

  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === null || event.key.startsWith(prefix)) refresh();
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [prefix]);

  const groups = useMemo(() => {
    const pinned: Project[] = [], visits: {project: Project; time: number}[] = [];
    for (const project of projects) {
      if (read(prefix + "pinned:" + project.id) === "1") pinned.push(project);
      else {
        const time = Number(read(prefix + "opened:" + project.id));
        if (Number.isFinite(time) && time > 0) visits.push({project, time});
      }
    }
    const recent = visits.sort((a, b) => b.time - a.time).slice(0, 6).map(visit => visit.project);
    const shown = new Set([...pinned, ...recent].map(project => project.id));
    return {pinned, recent, other: projects.filter(project => !shown.has(project.id))};
  }, [projects, prefix, read, revision]);

  function togglePin(id: string) {
    const key = prefix + "pinned:" + id;
    write(key, read(key) === "1" ? "" : "1");
  }
  return {...groups, togglePin};
}
