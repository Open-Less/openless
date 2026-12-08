// ESM resolve hook adding .ts to extension-less relative imports.
export async function resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('.') && !/\.[cm]?[jt]sx?$/.test(specifier)) {
    try {
      return await nextResolve(`${specifier}.ts`, context);
    } catch {
      // fall through to the default resolution for a clearer error
    }
  }
  return nextResolve(specifier, context);
}
