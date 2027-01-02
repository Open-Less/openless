import nativeHost from 'libopenless_harmony.so';
import { DictionaryEntry, NativeReply, StylePack } from '../../data/Types';

/**
 * Pure read-only list queries must not queue behind HarmonyApi.native()'s
 * credential-flush / voice-mirror serial queue: a pending secure-storage write
 * or slow voice mirror otherwise leaves dictionaries stuck on "正在读取词典…"
 * and style packs permanently empty. Read with a bounded timeout instead.
 */
export async function readLibraryList(command: string, timeoutMs: number = 10000): Promise<object> {
  let timer: number = -1;
  try {
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error('读取超时，请重试')), timeoutMs);
    });
    const wire: string = await Promise.race([nativeHost.invokeAsync(command, '{}'), timeout]);
    const reply = JSON.parse(wire) as NativeReply;
    if (!reply || typeof reply.ok !== 'boolean') throw new Error('读取结果格式异常，请重试');
    if (!reply.ok) {
      throw new Error(typeof reply.error === 'string' && reply.error.length > 0 ? reply.error : '后端调用失败');
    }
    const rows = command === 'list_vocab' || command === 'list_style_packs';
    if (reply.value === undefined || reply.value === null || typeof reply.value !== 'object' ||
      Array.isArray(reply.value) !== rows) {
      throw new Error('读取结果格式异常，请重试');
    }
    if (rows) {
      // Reject a partial snapshot before replacing rows or pruning selection.
      const ids = new Set<string>();
      for (const row of reply.value as Array<DictionaryEntry | StylePack>) {
        if (!row || typeof row.id !== 'string' || !row.id.trim() || ids.has(row.id)) {
          throw new Error('读取结果格式异常，请重试');
        }
        const label = command === 'list_vocab' ? (row as DictionaryEntry).phrase : (row as StylePack).name;
        if (typeof label !== 'string' || (row.enabled !== undefined && typeof row.enabled !== 'boolean')) {
          throw new Error('读取结果格式异常，请重试');
        }
        ids.add(row.id);
      }
    }
    return reply.value;
  } finally {
    if (timer >= 0) clearTimeout(timer);
  }
}
