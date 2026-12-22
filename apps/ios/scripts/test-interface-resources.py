#!/usr/bin/env python3
"""Read-only source/resource audit; does not prove runtime localization coverage."""
import json
from pathlib import Path
import re
import unittest

IOS = Path(__file__).resolve().parents[1]
STRING = re.compile(r'"(?:\\.|[^"\\])*"')
HAN = re.compile(r'[\u3400-\u9fff]')


def read_strings(language, table='Localizable'):
    result = {}
    path = IOS / 'Resources' / f'{language}.lproj' / f'{table}.strings'
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if not line.strip() or line.startswith('//'):
            continue
        match = re.fullmatch(r'("(?:\\.|[^"\\])*") = ("(?:\\.|[^"\\])*");', line)
        if not match:
            raise AssertionError(f'{path}:{number}: invalid strings entry')
        key, value = map(json.loads, match.groups())
        if key in result:
            raise AssertionError(f'{path}:{number}: duplicate key {key}')
        result[key] = value
    return result


class InterfaceResourceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.zh = read_strings('zh-Hans')
        cls.en = read_strings('en')

    def test_translations_match_across_locales(self):
        permissions = {'NSMicrophoneUsageDescription', 'NSSpeechRecognitionUsageDescription'}
        for table, zh, en in [
            ('Localizable', self.zh, self.en),
            ('InfoPlist', read_strings('zh-Hans', 'InfoPlist'), read_strings('en', 'InfoPlist')),
        ]:
            if table == 'InfoPlist':
                self.assertFalse(permissions - zh.keys())
            self.assertFalse(zh.keys() ^ en.keys(), f'{table} keys differ between locales')
            placeholders = re.compile(r'%(?:\d+\$)?(?:lld|ld|d|@|[.\d]*f)')
            for key in zh:
                with self.subTest(table=table, key=key):
                    self.assertTrue(zh[key].strip())
                    self.assertTrue(en[key].strip())
                    self.assertFalse(HAN.search(en[key]))
                    self.assertEqual(placeholders.findall(zh[key]), placeholders.findall(en[key]))

    def test_format_keys_have_helpers(self):
        helper = (IOS / 'Packages/OpenLessShared/Sources/OpenLessShared/InterfaceLocalizer.swift').read_text()
        for key in self.zh:
            if key.startswith('interface.'):
                with self.subTest(key=key):
                    self.assertIn(f'"{key}"', helper)

    def test_current_chinese_static_literals_have_resources(self):
        # Interpolated strings use explicit format keys; this checks static literals.
        paths = [*IOS.glob('App/**/*.swift'), *IOS.glob('Keyboard/**/*.swift'),
                 *IOS.glob('PlatformShared/**/*.swift'),
                 IOS / 'Packages/OpenLessShared/Sources/OpenLessShared/Contract.swift']
        for path in paths:
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if line.lstrip().startswith('//'):
                    continue
                for token in STRING.findall(line):
                    if HAN.search(token) and '\\(' not in token:
                        key = json.loads(token)
                        with self.subTest(source=f'{path.relative_to(IOS)}:{number}', key=key):
                            self.assertTrue(key in self.zh, 'Missing iOS translation')

    def test_desktop_translations_have_traceable_sources(self):
        shared = json.loads((IOS / 'Resources/SharedLocaleKeys.json').read_text())
        catalogs = {
            lang: json.loads((IOS.parents[1] / 'shared/locales' / f'{lang}.json').read_text())
            for lang in ('zh-CN', 'en')
        }
        self.assertGreaterEqual(len(shared), 60)
        for key, source in shared.items():
            self.assertTrue(key in self.zh, f'Unknown iOS key for {source}')
            for language, catalog in catalogs.items():
                with self.subTest(source=source, language=language):
                    value = catalog
                    for part in source.split('.'):
                        value = value[part]
                    self.assertIsInstance(value, str)
                    self.assertTrue(value.strip())


if __name__ == '__main__':
    unittest.main(verbosity=2)
