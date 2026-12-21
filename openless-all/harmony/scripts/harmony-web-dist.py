#!/usr/bin/env python3
"""Validate, adapt, and stage a verified HarmonyOS ArkWeb frontend dist.

Subcommands:
  validate-dist <dist-dir> [--forbid-probes]
  stage-dist <dist-dir> <target-web-dir> [--enable-probes] [--forbid-probes]
  validate-hap-web <hap-path> [--forbid-probes]

Until native ArkUI replaces entry/src/main/ets/pages/Index.ets, HarmonyOS main-app
packaging requires an explicit, verified standalone ArkWeb frontend dist passed via
OPENLESS_HARMONY_WEB_DIST. Placeholder status pages are rejected.
"""

from html.parser import HTMLParser
import os
from pathlib import Path
import posixpath
import re
import shutil
import sys
import zipfile

PLACEHOLDER_MARKERS = (
    'OpenLess HarmonyOS Native Host',
    '原生 ArkUI 主界面待后续接入',
    'OpenLessHarmonyApi bridge unavailable',
)

PROBE_MARKERS = (
    '[OpenLess System Probe]',
    '__test_style_pack_roundtrip',
    '__test_rime_roundtrip',
    '__test_voice_roundtrip',
)

BRIDGE_IDENTIFIER = 'OpenLessHarmonyApi'
NON_APP_SCRIPT_NAMES = frozenset({'startup.js'})
JS_EXTENSIONS = frozenset({'.js', '.mjs'})

STARTUP_PROBE_SNIPPET = """<script>
window.addEventListener('error', function(e) { console.error('[OpenLess Boot] ' + e.message); });
window.addEventListener('unhandledrejection', function(e) { console.error('[OpenLess Boot] ' + String(e.reason)); });
window.addEventListener('load', function() {
  setTimeout(function() {
    if (window.OpenLessHarmonyApi && window.OpenLessHarmonyApi.request) {
      var api = window.OpenLessHarmonyApi;
      ['get_startup_snapshot', 'get_settings', 'list_history', 'list_vocab', 'list_microphone_devices', 'check_microphone_permission', 'check_network', 'list_channels', 'list_provider_descriptors', 'marketplace_auth_status', '__test_style_pack_roundtrip', '__test_rime_roundtrip', '__test_voice_roundtrip'].forEach(function(cmd) {
        var id = api.request(cmd, JSON.stringify({kind:'asr'}));
        var poll = function() {
          var wire = api.takeResult(id);
          if (!wire) { setTimeout(poll, 50); return; }
          var result = JSON.parse(wire);
          console.info('[OpenLess System Probe] ' + JSON.stringify({command:cmd,ok:result.ok,count:Array.isArray(result.value)?result.value.length:undefined,error:result.error}));
        };
        poll();
      });
    }
    var root = document.getElementById('root');
    console.info('[OpenLess Render] ' + JSON.stringify({children: root && root.childElementCount, hasText: !!(root && root.innerText.trim())}));
  }, 2000);
});
</script>"""


class ValidationError(Exception):
    pass


class ArkWebIndexParser(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.has_root_mount = False
        self.scripts = []
        self.links = []

    def handle_starttag(self, tag, attrs):
        attr_map = {}
        for k, v in attrs:
            key = k.lower()
            attr_map[key] = v

        if attr_map.get('id') == 'root':
            self.has_root_mount = True

        if tag == 'script':
            self.scripts.append({
                'src': attr_map.get('src'),
                'type': (attr_map.get('type') or '').strip().lower(),
                'has_defer': 'defer' in attr_map,
            })
        elif tag == 'link':
            rel_tokens = set((attr_map.get('rel') or '').lower().split())
            self.links.append({
                'rel': rel_tokens,
                'href': attr_map.get('href'),
            })


def normalize_relative_asset(ref: str, kind: str) -> str:
    if ref is None:
        raise ValidationError(f'{kind} is missing path attribute')
    raw = ref.strip()
    if not raw:
        raise ValidationError(f'{kind} has an empty path')
    lower = raw.lower()
    if lower.startswith(('http://', 'https://', '//', 'data:', 'javascript:', 'blob:', 'file:')):
        raise ValidationError(
            f'{kind} references non-local URL {raw!r}; ArkWeb $rawfile requires bundled local relative assets'
        )
    if '\\' in raw:
        raise ValidationError(f'{kind} contains invalid backslash path {raw!r}')
    path_only = raw.split('#', 1)[0].split('?', 1)[0]
    if not path_only:
        raise ValidationError(f'{kind} resolves to an empty asset path: {raw!r}')
    if path_only.startswith('/'):
        raise ValidationError(
            f'{kind} uses root-absolute path {raw!r}; ArkWeb $rawfile(\'web/index.html\') requires relative paths (build with --base=./)'
        )
    normalized = posixpath.normpath(path_only)
    if normalized in ('.', '..') or normalized.startswith('../') or normalized.startswith('/'):
        raise ValidationError(f'{kind} escapes web root: {raw!r}')
    return normalized


def has_executable_js(text: str) -> bool:
    without_block = re.sub(r'/\*.*?\*/', '', text, flags=re.S)
    meaningful_lines = []
    for line in without_block.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith('//'):
            continue
        meaningful_lines.append(stripped)
    return bool(''.join(meaningful_lines))


def find_probe_marker(text: str):
    for marker in PROBE_MARKERS:
        if marker in text:
            return marker
    return None


def validate_web_tree(
    read_bytes,
    stat_size,
    label: str,
    *,
    require_arkweb_adapted: bool = False,
    forbid_probes: bool = False,
):
    index_size = stat_size('index.html')
    if index_size is None:
        raise ValidationError(f'{label}: missing index.html')
    if index_size <= 0:
        raise ValidationError(f'{label}: index.html is empty')

    try:
        index_html = read_bytes('index.html').decode('utf-8')
    except UnicodeDecodeError as exc:
        raise ValidationError(f'{label}: index.html is not valid UTF-8 ({exc})') from exc

    for marker in PLACEHOLDER_MARKERS:
        if marker in index_html:
            raise ValidationError(
                f'{label}: index.html contains disallowed placeholder/status-page marker ({marker!r})'
            )

    parser = ArkWebIndexParser()
    parser.feed(index_html)
    parser.close()

    if not parser.has_root_mount:
        raise ValidationError(
            f'{label}: index.html is missing required app mount container id="root" expected by pages/Index.ets'
        )

    probes_found = False
    probe_hit = find_probe_marker(index_html)
    if probe_hit:
        probes_found = True
        if forbid_probes:
            raise ValidationError(
                f'{label}: index.html contains forbidden startup probe marker ({probe_hit!r})'
            )

    referenced_stylesheets = []
    for link in parser.links:
        rel = link['rel']
        if 'modulepreload' in rel:
            raise ValidationError(
                f'{label}: index.html contains <link rel="modulepreload"> ({link["href"]!r}); '
                'HarmonyOS ArkWeb $rawfile requires a single-bundle IIFE build with modulePreload disabled'
            )
        if rel & {'stylesheet', 'preload'}:
            asset_rel = normalize_relative_asset(link['href'], '<link> asset')
            size = stat_size(asset_rel)
            if size is None:
                raise ValidationError(f'{label}: index.html references missing asset {asset_rel!r}')
            if size <= 0:
                raise ValidationError(f'{label}: referenced asset {asset_rel!r} is empty')
            if 'stylesheet' in rel:
                referenced_stylesheets.append(asset_rel)

    referenced_scripts = []
    app_scripts = []
    bridge_found = False

    for script in parser.scripts:
        src = script['src']
        script_type = script['type']
        if src is None:
            if script_type == 'module':
                raise ValidationError(
                    f'{label}: inline <script type="module"> is not supported in ArkWeb $rawfile'
                )
            continue

        if require_arkweb_adapted and script_type == 'module':
            raise ValidationError(
                f'{label}: packaged index.html still contains <script type="module" src={src!r}>; '
                'ArkWeb $rawfile cannot load ES modules over rawfile'
            )

        asset_rel = normalize_relative_asset(src, '<script src>')
        size = stat_size(asset_rel)
        if size is None:
            raise ValidationError(f'{label}: index.html references missing script {asset_rel!r}')
        if size <= 0:
            raise ValidationError(f'{label}: referenced script {asset_rel!r} is empty')

        try:
            js_text = read_bytes(asset_rel).decode('utf-8')
        except UnicodeDecodeError as exc:
            raise ValidationError(f'{label}: referenced script {asset_rel!r} is not valid UTF-8 ({exc})') from exc

        if not has_executable_js(js_text):
            raise ValidationError(f'{label}: referenced script {asset_rel!r} contains no executable JavaScript')

        js_probe = find_probe_marker(js_text)
        if js_probe:
            probes_found = True
            if forbid_probes:
                raise ValidationError(
                    f'{label}: script {asset_rel!r} contains forbidden startup probe marker ({js_probe!r})'
                )

        referenced_scripts.append(asset_rel)
        base_name = posixpath.basename(asset_rel)
        ext = posixpath.splitext(base_name)[1].lower()
        if ext in JS_EXTENSIONS and base_name not in NON_APP_SCRIPT_NAMES:
            app_scripts.append(asset_rel)
            if BRIDGE_IDENTIFIER in js_text:
                bridge_found = True

    if not app_scripts:
        raise ValidationError(
            f'{label}: index.html references no real local application JavaScript bundle '
            '(inline status pages or bootstrap-only scripts are rejected)'
        )

    if not bridge_found:
        raise ValidationError(
            f'{label}: referenced application JS bundle(s) {app_scripts} do not reference '
            f'{BRIDGE_IDENTIFIER!r} exposed by pages/Index.ets; provide a verified HarmonyOS ArkWeb build'
        )

    return {
        'scripts': referenced_scripts,
        'app_scripts': app_scripts,
        'stylesheets': referenced_stylesheets,
        'probes_found': probes_found,
    }


def ensure_no_escaping_symlinks(root: Path):
    resolved_root = Path(os.path.realpath(root))
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        current = Path(dirpath)
        for name in dirnames + filenames:
            candidate = current / name
            if candidate.is_symlink():
                if not candidate.exists():
                    raise ValidationError(f'web dist contains broken symlink: {candidate}')
                target = Path(os.path.realpath(candidate))
                if target != resolved_root and resolved_root not in target.parents:
                    raise ValidationError(
                        f'web dist contains symlink escaping root: {candidate} -> {target}'
                    )


def validate_dist_dir(dist_dir: Path, *, require_arkweb_adapted: bool = False, forbid_probes: bool = False):
    if not dist_dir.exists() or not dist_dir.is_dir():
        raise ValidationError(f'OPENLESS_HARMONY_WEB_DIST is not an existing directory: {dist_dir}')
    ensure_no_escaping_symlinks(dist_dir)
    resolved_root = Path(os.path.realpath(dist_dir))

    def resolve_entry(rel: str) -> Path:
        candidate = dist_dir / rel
        resolved = Path(os.path.realpath(candidate))
        if resolved != resolved_root and resolved_root not in resolved.parents:
            raise ValidationError(f'asset path escapes OPENLESS_HARMONY_WEB_DIST: {rel!r}')
        return candidate

    def stat_size(rel: str):
        path = resolve_entry(rel)
        if not path.is_file():
            return None
        return path.stat().st_size

    def read_bytes(rel: str) -> bytes:
        return resolve_entry(rel).read_bytes()

    return validate_web_tree(
        read_bytes,
        stat_size,
        f'web dist ({dist_dir})',
        require_arkweb_adapted=require_arkweb_adapted,
        forbid_probes=forbid_probes,
    )


def adapt_index_html(html: str, *, enable_probes: bool) -> str:
    def rewrite_script_tag(match):
        tag = match.group(0)
        tag = re.sub(r'''\s+type\s*=\s*(?:"module"|'module'|module\b)''', '', tag, flags=re.I)
        tag = re.sub(r'''\s+crossorigin\b(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?''', '', tag, flags=re.I)
        if re.search(r'''\bsrc\s*=''', tag, flags=re.I) and not re.search(r'''\bdefer\b''', tag, flags=re.I):
            tag = re.sub(r'^<script\b', '<script defer', tag, count=1, flags=re.I)
        return tag

    def rewrite_link_tag(match):
        tag = match.group(0)
        tag = re.sub(r'''\s+crossorigin\b(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?''', '', tag, flags=re.I)
        return tag

    adapted = re.sub(r'<script\b[^>]*>', rewrite_script_tag, html, flags=re.I)
    adapted = re.sub(r'<link\b[^>]*>', rewrite_link_tag, adapted, flags=re.I)

    if enable_probes:
        matches = list(re.finditer(r'</body\s*>', adapted, flags=re.I))
        if not matches:
            raise ValidationError('cannot inject startup probes: index.html has no </body> tag')
        last = matches[-1]
        adapted = adapted[:last.start()] + STARTUP_PROBE_SNIPPET + adapted[last.start():]

    return adapted


def copy_tree_writable(src: Path, dst: Path):
    dst.mkdir(parents=True, exist_ok=True)
    for dirpath, dirnames, filenames in os.walk(src, followlinks=False):
        rel_dir = Path(dirpath).relative_to(src)
        out_dir = dst / rel_dir
        out_dir.mkdir(parents=True, exist_ok=True)
        os.chmod(out_dir, 0o755)
        for name in filenames:
            src_file = Path(dirpath) / name
            dst_file = out_dir / name
            shutil.copyfile(src_file, dst_file)
            os.chmod(dst_file, 0o644)


def stage_dist(dist_dir: Path, target_web_dir: Path, *, enable_probes: bool, forbid_probes: bool):
    if enable_probes and forbid_probes:
        raise ValidationError('startup probes cannot be enabled when probes are forbidden')

    validate_dist_dir(dist_dir, require_arkweb_adapted=False, forbid_probes=forbid_probes)

    resolved_src = Path(os.path.realpath(dist_dir))
    resolved_dst = Path(os.path.realpath(target_web_dir))
    if (
        resolved_src == resolved_dst
        or resolved_src in resolved_dst.parents
        or resolved_dst in resolved_src.parents
    ):
        raise ValidationError(
            f'staging web target {target_web_dir} must not overlap OPENLESS_HARMONY_WEB_DIST {dist_dir}'
        )

    if target_web_dir.exists() and any(target_web_dir.iterdir()):
        raise ValidationError(f'staging web target must be empty: {target_web_dir}')

    copy_tree_writable(dist_dir, target_web_dir)

    index_path = target_web_dir / 'index.html'
    adapted_html = adapt_index_html(index_path.read_text(encoding='utf-8'), enable_probes=enable_probes)
    index_path.write_text(adapted_html, encoding='utf-8')

    return validate_dist_dir(
        target_web_dir,
        require_arkweb_adapted=True,
        forbid_probes=forbid_probes,
    )


def validate_hap_web(hap_path: Path, *, forbid_probes: bool):
    if not hap_path.is_file():
        raise ValidationError(f'missing HAP archive: {hap_path}')
    prefix = 'resources/rawfile/web/'
    with zipfile.ZipFile(hap_path, 'r') as zf:
        entries = {}
        for info in zf.infolist():
            name = info.filename
            if not name.startswith(prefix) or name.endswith('/'):
                continue
            rel = name[len(prefix):]
            norm = posixpath.normpath(rel)
            if norm != rel or norm.startswith('../') or norm.startswith('/'):
                raise ValidationError(f'HAP contains unsafe web entry path: {name!r}')
            entries[rel] = info

        def stat_size(rel: str):
            info = entries.get(rel)
            return None if info is None else info.file_size

        def read_bytes(rel: str) -> bytes:
            return zf.read(prefix + rel)

        return validate_web_tree(
            read_bytes,
            stat_size,
            f'HAP ({hap_path.name})',
            require_arkweb_adapted=True,
            forbid_probes=forbid_probes,
        )


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)

    cmd = args.pop(0)
    forbid_probes = False
    enable_probes = False
    positional = []

    for arg in args:
        if arg == '--forbid-probes':
            forbid_probes = True
        elif arg == '--enable-probes':
            enable_probes = True
        elif arg.startswith('--'):
            sys.exit(f'error: unknown option {arg!r}')
        else:
            positional.append(arg)

    try:
        if cmd == 'validate-dist':
            if len(positional) != 1:
                sys.exit('usage: harmony-web-dist.py validate-dist <dist-dir> [--forbid-probes]')
            summary = validate_dist_dir(Path(positional[0]), forbid_probes=forbid_probes)
        elif cmd == 'stage-dist':
            if len(positional) != 2:
                sys.exit(
                    'usage: harmony-web-dist.py stage-dist <dist-dir> <target-web-dir> '
                    '[--enable-probes] [--forbid-probes]'
                )
            summary = stage_dist(
                Path(positional[0]),
                Path(positional[1]),
                enable_probes=enable_probes,
                forbid_probes=forbid_probes,
            )
        elif cmd == 'validate-hap-web':
            if len(positional) != 1:
                sys.exit('usage: harmony-web-dist.py validate-hap-web <hap-path> [--forbid-probes]')
            summary = validate_hap_web(Path(positional[0]), forbid_probes=forbid_probes)
        else:
            sys.exit(f'error: unknown subcommand {cmd!r}')
    except ValidationError as exc:
        sys.exit(f'error: {exc}')

    probes_state = 'present' if summary['probes_found'] else 'absent'
    print(
        f"web: index.html + {len(summary['app_scripts'])} app bundle(s), "
        f"{len(summary['stylesheets'])} stylesheet(s), probes={probes_state}"
    )


if __name__ == '__main__':
    main()
