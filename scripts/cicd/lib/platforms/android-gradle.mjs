import { setTimeout } from 'node:timers/promises';
import { runCommand } from '../context.mjs';

// The plugin portal redirects artifacts to Maven Central, whose shared runner
// IPs can be rate-limited. Retry downloads, never compilation or test failures.
export function isTransientGradleDownloadFailure(output) {
  return /Could not (?:GET|HEAD) ['"]https?:\/\/[^\r\n]+(?:Received status code (?:429|502|503|504)\b|Connection reset|Read timed out|Connect timed out)/i.test(output);
}

export async function runAndroidGradle(
  command,
  args,
  options = {},
  { run = runCommand, wait = setTimeout, log = (text) => process.stdout.write(text) } = {},
) {
  const backoffMs = [15_000, 30_000, 60_000];
  for (let attempt = 0; ; attempt += 1) {
    const result = run(command, args, { ...options, capture: true, allowFailure: true });
    // Preserve diagnostics on every attempt, including the final failure.
    log(result.stdout || '');
    log(result.stderr || '');
    if (result.status === 0) return result;
    if (
      result.error ||
      attempt === backoffMs.length ||
      !isTransientGradleDownloadFailure(`${result.stdout}\n${result.stderr}`)
    ) {
      throw new Error(`Android Gradle failed with exit code ${result.status}${result.error ? `: ${result.error.message}` : ''}`);
    }
    const delay = backoffMs[attempt];
    log(`Transient Gradle dependency download failure; retry ${attempt + 1}/${backoffMs.length} in ${delay / 1000}s.\n`);
    await wait(delay);
  }
}
