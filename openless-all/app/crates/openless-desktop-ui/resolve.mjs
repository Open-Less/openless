export function resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('./') && !specifier.endsWith('.ts') && context.parentURL?.endsWith('.ts')) {
    return nextResolve(`${specifier}.ts`, context);
  }
  return nextResolve(specifier, context);
}
