type Activation = {
  extension_key: string;
  status: string;
  manifest_version?: string | null;
  runtime_compatible?: boolean;
};

export function projectRights(permissions: readonly string[], restricted: unknown) {
  return restricted === false && permissions.includes("project.read") ? new Set(permissions) : null;
}

export function moduleReady(activation: Activation | undefined, key: string, version: string) {
  return activation?.extension_key === key && activation.status === "active" &&
    activation.manifest_version === version && activation.runtime_compatible === true;
}

export function verifiedMcp(value: unknown, origin: string) {
  if (!value || typeof value !== "object" || !origin.startsWith("https://")) return false;
  return "resource" in value && value.resource === origin + "/mcp" &&
    "authorization_servers" in value && Array.isArray(value.authorization_servers) &&
    value.authorization_servers.includes(origin + "/auth/v1/");
}
