import {useEffect, useState} from "react";
import type {ApiClient} from "../../../../../packages/client-sdk/src/http";
import {actorClient} from "./session";

export function useActorClient(parent: ApiClient, accountId: string) {
  const [bound, setBound] = useState<{parent: ApiClient; accountId: string; client: ApiClient}>();
  useEffect(() => {
    const lifetime = new AbortController();
    setBound({parent, accountId, client: actorClient(parent, accountId, lifetime.signal)});
    return () => lifetime.abort();
  }, [parent, accountId]);
  return bound?.parent === parent && bound.accountId === accountId ? bound.client : null;
}
