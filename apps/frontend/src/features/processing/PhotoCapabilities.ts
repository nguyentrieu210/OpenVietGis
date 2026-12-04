/** Match the versioned Rust desktop_capabilities receipt, including provider refusal reasons. */
export function photoProviders(value: unknown) {
  if (!value || typeof value !== "object" || !("protocol_version" in value) ||
      value.protocol_version !== 1 || !("native_window" in value) || value.native_window !== true) {
    throw new Error("Unsupported Desktop IPC");
  }
  const caps = value as Record<string, unknown>;
  const provider = (name: "photo_sparse" | "photo_dense") => {
    const reason = caps[name + "_reason"];
    return {
      available: caps[name] === true && reason == null,
      reason: typeof reason === "string" ? reason : null,
    };
  };
  return {sparse: provider("photo_sparse"), dense: provider("photo_dense"),
    importSparse: caps.photo_sparse_import === true};
}
