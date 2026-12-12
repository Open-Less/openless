#!/usr/bin/env python3
"""Actual librime Wubi tests. Only use a disposable user profile.
IME_PRO_RIME_LIBRARY / IME_PRO_RIME_DATA / IME_PRO_RIME_USER and
IME_HARMONY_LIVE_LIBRARY (real Core C ABI) are required.
This does not replace Android/Harmony device acceptance.
"""
import ctypes
import json
import os
from pathlib import Path

lib = ctypes.CDLL(os.environ['IME_PRO_RIME_LIBRARY'])
lib.openless_rime_request.argtypes = [ctypes.c_char_p] * 3
lib.openless_rime_request.restype = ctypes.c_void_p
lib.openless_rime_free.argtypes = [ctypes.c_void_p]


def call(op, session='', arg='', ok=True):
    ptr = lib.openless_rime_request(op.encode(), session.encode(), arg.encode())
    assert ptr
    try:
        result = json.loads(ctypes.string_at(ptr))
    finally:
        lib.openless_rime_free(ptr)
    assert result['ok'] == ok, result
    return result


core = ctypes.CDLL(os.environ['IME_HARMONY_LIVE_LIBRARY'])
core.openless_ime_actor_live_call.argtypes = [ctypes.c_char_p] * 3
core.openless_ime_actor_live_call.restype = ctypes.c_void_p
core.openless_free.argtypes = [ctypes.c_void_p]
lib.openless_rime_bind_resources.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
lib.openless_rime_bind_resources.restype = None
lib.openless_rime_bind_resources(core.openless_ime_rime_acquire, core.openless_ime_rime_release)


def native(op, handle='', payload='', ok=True):
    ptr = core.openless_ime_actor_live_call(op.encode(), handle.encode(), payload.encode())
    assert ptr
    try:
        result = json.loads(ctypes.string_at(ptr))
    finally:
        core.openless_free(ptr)
    assert result['ok'] == ok, result
    return result


def verify_core(scheme, code, candidates, expected):
    handle = native('create', payload='{"dataset":"101","replica":"auto"}')['handle']
    request = 0
    state = {'editor': '1', 'document_revision': '1', 'selection': {'start': 0, 'end': 0},
             'field': 'normal', 'verified': True, 'composing_region': False, 'document': ''}

    def send(**body):
        nonlocal request
        request += 1
        result = json.loads(native('dispatch', handle, json.dumps(
            {'version': 1, 'request': str(request), 'command': body}))['response'])
        assert not any(e['event'] == 'rejected' for e in result['events']), result
        return result['events']

    def event(events, name):
        return next(e for e in events if e['event'] == name)

    try:
        native('state', handle, json.dumps(state))
        send(command='enter_editor', editor='1', field='normal', allow_learning=False, target='verified')
        send(command='refresh_context', document_revision='1', selection=state['selection'], composition='', before='', after='')
        send(command='configure_pro', config={'scheme': scheme, 't9': True, 'fuzzy': 1023})
        scope = event(send(command='refresh_context', document_revision='1', selection=state['selection'], composition=code, before='', after=''), 'state')['scope']
        plan = event(send(command='plan_pro', scope=scope, input=code, english=False), 'pro_planned')
        assert plan['queries'] == [code] and not plan['syllables']
        snapshot = event(send(command='publish_pro', ticket=plan['ticket'], results=[candidates[:16]],
                              clock={'year': 2026, 'month': 12, 'day': 5, 'hour': 9, 'minute': 7}), 'state')['snapshot']
        row = next(c for c in snapshot['candidates'] if c['text'] == expected)
        assert native('take', handle)['write'] is None, 'preview wrote to editor'
        send(command='lock_and_commit', revision=snapshot['revision'], candidate=row['id'], learning=None)
        grant = native('take', handle)['write']
        assert grant['text'] == expected and grant['consume_end'] == len(code)
        claim = json.dumps({'token': grant['token'], 'state': state, 'grant': grant})
        native('claim', handle, claim)
        native('claim', handle, claim, ok=False)
        assert native('take', handle)['write'] is None
        # Deterministic native editor receipt. Encoding comments are NOT part of grant text.
        state.update(document=expected, document_revision='2', selection={'start': len(expected), 'end': len(expected)})
        native('state', handle, json.dumps(state))
        ack = event(send(command='ack_host_write', token=grant['token'], outcome='applied'), 'acked')
        assert ack['consumed'] is not None
    finally:
        native('destroy', handle)


user = Path(os.environ['IME_PRO_RIME_USER'])
assert not user.exists(), 'test requires a NEW disposable profile'
user.mkdir(parents=True)
call('initialize', os.environ['IME_PRO_RIME_DATA'], str(user))
call('create_wubi', arg='pinyin_simp', ok=False)
for scheme in ['wubi86', 'wubi98']:
    session = call('create_wubi', arg=scheme)['session']
    for code, expected in [('a', '工'), ('gggg', '王'), ('wqiy', '你'), ('wqwu', '你们'), ('wq', '你'),
                           ('trnt' if scheme == 'wubi86' else 'trny', '我')]:
        call('clear', session)
        for char in code:
            state = call('key', session, str(ord(char)))
            assert state['commit'] == '', (scheme, code, 'unexpected auto-commit')
        state = call('candidates', session)
        assert expected in state['candidates'], (scheme, code, state)
        assert len(state['comments']) == len(state['candidates'])
        if len(code) < 4:
            assert any(state['comments']), 'completion must expose encoding hints'
        index = state['candidates'].index(expected)
        call('select_absolute', session, f'{index}@{state["revision"] - 1}', ok=False)
        selected = call('select_absolute', session, f'{index}@{state["revision"]}')
        assert selected['commit'] == expected and selected['input'] == ''
        call('key', session, str(ord('a')), ok=False)
        assert call('state', session)['commit'] == expected, 'pending text lost before ack'
        assert call('ack', session)['commit'] == ''
        verify_core(scheme, code, state['candidates'], expected)
    call('destroy', session)
assert not list(user.glob('wubi*.userdb')), 'private Wubi decoder must not create a user dictionary'
print('Real Rime + Core C ABI Wubi86/Wubi98: explicit selection, comments, stale revision, pending commit, one-shot claim, transaction ack, no Wubi userdb PASS', flush=True)
