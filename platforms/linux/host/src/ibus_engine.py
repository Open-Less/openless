"""Optional IBus Engine. Private JSON pipes only; never log document contents.
Registration is explicit; the user must select OpenLess in IBus. This is not
permission to call CommitText on an unrelated engine's input context.
"""
import json, sys, threading, uuid

class Proof:
    def __init__(self):
        self.epoch = 0
        self.focused = self.enabled = self.have_text = False
        self.purpose = None
        self.hints = 0
        self.text, self.cursor, self.anchor = '', 0, 0
    def invalidate(self):
        self.epoch += 1
        self.have_text = False
    def protected(self):
        return (self.focused and self.enabled and
                (self.purpose is None or self.purpose in (8, 9, 10) or bool(self.hints & (2048 | 4096))))
    def ready(self):
        return (self.focused and self.enabled and self.have_text and not self.protected()
                and 0 <= self.cursor == self.anchor <= len(self.text) <= 65536)
    def snapshot(self):
        return self.epoch, self.text, self.cursor, self.anchor

def self_test():
    p = Proof()
    assert not p.ready()
    p.focused = p.enabled = p.have_text = True
    p.purpose = 0
    p.text, p.cursor, p.anchor = 'aね🙂', 3, 3
    assert p.ready()
    before = p.snapshot()
    after_text = p.text[:p.cursor] + 'ok' + p.text[p.cursor:]
    expected_after = (p.epoch, after_text, p.cursor + 2, p.cursor + 2)
    p.text, p.cursor, p.anchor = after_text, p.cursor + 2, p.cursor + 2
    assert p.ready() and p.snapshot() == expected_after
    p.cursor -= 1
    assert p.snapshot() != expected_after
    p.cursor += 1
    p.anchor = 0
    assert not p.ready()
    p.anchor = p.cursor
    for purpose in (None, 8, 9, 10):
        p.purpose = purpose
        assert p.protected() and not p.ready()
    p.purpose = 0
    p.hints = 4096
    assert p.protected() and not p.ready()
    p.hints = 0
    p.invalidate()
    assert before != p.snapshot() and p.snapshot() != expected_after and not p.ready()
    print('IBus proof self-test passed')

if '--self-test' in sys.argv:
    self_test()
    sys.exit(0)

import gi
gi.require_version('IBus', '1.0')
from gi.repository import IBus, GLib
IBus.init()
bus = IBus.Bus.new()
if not bus.is_connected():
    sys.exit(2)
engines, tickets, return_tickets = [], {}, {}
loop = GLib.MainLoop()

def reply(request, result):
    print(json.dumps({'id': request.get('id'), 'result': result}, ensure_ascii=True), flush=True)

class Engine(IBus.Engine):
    def __init__(self, connection, path):
        super().__init__(connection=connection, object_path=path)
        self.proof = Proof()
        engines.append(self)
    def do_enable(self):
        self.proof.enabled = True
        self.get_surrounding_text()
    def do_disable(self):
        self.proof.enabled = False
        self.proof.invalidate()
    def do_focus_in(self):
        self.proof.invalidate()
        self.proof.focused = True
        self.proof.purpose = None
        self.get_surrounding_text()
    def do_focus_out(self):
        self.proof.focused = False
        self.proof.invalidate()
    def do_focus_in_id(self, _object_path, _client):
        self.do_focus_in()
    def do_focus_out_id(self, _object_path):
        self.do_focus_out()
    def do_reset(self):
        self.proof.invalidate()
        self.get_surrounding_text()
    def do_set_content_type(self, purpose, hints):
        if (self.proof.purpose, self.proof.hints) != (purpose, hints):
            self.proof.epoch += 1
        self.proof.purpose, self.proof.hints = purpose, hints
    def do_set_surrounding_text(self, text, cursor, anchor):
        value = text.get_text()
        if len(value) > 65536:
            self.proof.invalidate()
            return
        self.proof.text, self.proof.cursor, self.proof.anchor = value, cursor, anchor
        self.proof.have_text = True
    def do_process_key_event(self, _keyval, _keycode, _state):
        return False  # No global key interception or implicit IME switching.

class Factory(IBus.Factory):
    def __init__(self):
        super().__init__(connection=bus.get_connection(), object_path=IBus.PATH_FACTORY)
    def do_create_engine(self, name):
        if name != 'openless':
            return None
        return Engine(bus.get_connection(), '/org/openless/IBus/Engine/' + uuid.uuid4().hex)

factory = Factory()
component = IBus.Component.new('org.openless.IBus', 'OpenLess explicit input engine', '1.0', 'AGPL-3.0-only', 'OpenLess', 'https://openless.top', '', '')
component.add_engine(IBus.EngineDesc.new('openless', 'OpenLess', 'Select explicitly for verified OpenLess commits', 'en', 'AGPL-3.0-only', 'OpenLess', 'audio-input-microphone', 'default'))
registered = bus.register_component(component)
bus.connect('disconnected', lambda *_: loop.quit())

def dispatch(request):
    op = request.get('op')
    if op == 'status':
        reply(request, {'registered': bool(registered), 'selected': any(e.proof.ready() for e in engines)})
    elif op == 'capture':
        selected = [e for e in engines if e.proof.ready()]
        if any(e.proof.protected() for e in engines):
            reply(request, {'protected': True})
        elif len(selected) != 1 or len(tickets) >= 256:
            reply(request, None)
        else:
            ticket = uuid.uuid4().hex
            tickets[ticket] = selected[0], selected[0].proof.snapshot()
            reply(request, ticket)
    elif op == 'cancel':
        ticket = request.get('ticket')
        tickets.pop(ticket, None)
        return_tickets.pop(ticket, None)
        reply(request, True)
    elif op == 'commit':
        ticket = request.get('ticket')
        target = tickets.pop(ticket, None)  # consume BEFORE dispatch
        return_tickets.pop(ticket, None)
        text = request.get('text', '')
        if not target or not target[0].proof.ready() or target[0].proof.snapshot() != target[1]:
            reply(request, 'revoked')
        elif not isinstance(text, str) or '\x00' in text or len(text) > 65536:
            reply(request, 'not_written')
        else:
            engine, before = target
            epoch, original, cursor, _ = before
            expected = original[:cursor] + text + original[cursor:]
            if len(expected) > 65536:
                reply(request, 'not_written')
                return False
            engine.commit_text(IBus.Text.new_from_string(text))
            attempts = [0]
            def receipt():
                attempts[0] += 1
                p = engine.proof
                if p.ready() and p.epoch == epoch and p.text == expected and p.cursor == p.anchor == cursor + len(text):
                    if ticket and len(return_tickets) < 256:
                        return_tickets[ticket] = (engine, (epoch, expected, cursor + len(text), cursor + len(text)))
                    reply(request, 'inserted')
                    return False
                if attempts[0] >= 10 or not p.focused or p.epoch != epoch:
                    reply(request, 'unknown')
                    return False
                return True
            GLib.timeout_add(50, receipt)
    elif op == 'send_return':
        target = return_tickets.pop(request.get('ticket'), None)
        if not target:
            reply(request, False)
        else:
            engine, expected_snapshot = target
            if not engine.proof.ready() or engine.proof.snapshot() != expected_snapshot:
                reply(request, False)
            else:
                engine.forward_key_event(IBus.KEY_Return, 0, 0)
                engine.forward_key_event(IBus.KEY_Return, 0, IBus.ModifierType.RELEASE_MASK)
                reply(request, True)
    else:
        reply(request, None)
    return False

def reader():
    try:
        while True:
            line = sys.stdin.buffer.readline(262145)
            if not line or len(line) > 262144:
                break
            request = json.loads(line)
            GLib.idle_add(dispatch, request)
    except Exception:
        pass
    GLib.idle_add(loop.quit)
threading.Thread(target=reader, daemon=True).start()
loop.run()
