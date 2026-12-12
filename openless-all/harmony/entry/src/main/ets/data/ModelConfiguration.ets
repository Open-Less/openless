import { url } from '@kit.ArkTS';
import { EndpointPreset, ProviderDescriptor } from './Types';

/** Fast form feedback only. Rust provider validation remains authoritative. URL is API 8. */
export class ModelConfiguration {
  static validEndpoint(value: string, kind: string): boolean {
    if (/[\s#]/.test(value)) return false;
    try {
      const parsed: url.URL = new url.URL(value);
      const schemes: string[] = kind === 'asr' ? ['http:', 'https:', 'ws:', 'wss:'] : ['http:', 'https:'];
      return schemes.includes(parsed.protocol) && parsed.hostname.length > 0 &&
        parsed.username.length === 0 && parsed.password.length === 0;
    } catch (_) { return false; }
  }

  private static normalized(value: string): string {
    try {
      const parsed: url.URL = new url.URL(value);
      return parsed.origin + parsed.pathname.replace(/\/+$/, '')
        .replace(/\/(chat\/completions|responses|messages|models)$/, '').replace(/\/+$/, '') + parsed.search;
    } catch (_) { return value.trim(); }
  }

  static keyRequired(descriptor: ProviderDescriptor, endpoint: string): boolean {
    if (descriptor.authRequirement === 'endpoint_model_optional_api_key') return false;
    if (descriptor.authRequirement !== 'api_key_unless_custom_endpoint') return true;
    if (endpoint.length === 0) return true;
    const current: string = ModelConfiguration.normalized(endpoint);
    if (current === ModelConfiguration.normalized(descriptor.defaultEndpoint ?? '')) return true;
    return (descriptor.endpointPresets ?? []).some((preset: EndpointPreset) =>
      current.replace(/\/v3$/, '') === ModelConfiguration.normalized(preset.endpoint).replace(/\/v3$/, ''));
  }
}
