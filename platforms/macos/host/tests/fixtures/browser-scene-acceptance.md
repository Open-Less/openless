# Check native browser accessibility on macOS

Serve this directory with `python3 -B -m http.server 8765 --bind 127.0.0.1`. Open [the fixture](http://127.0.0.1:8765/browser-scene.html) in Safari, Chrome, Edge, ego lite, Dia and the ChatGPT desktop browser. Use synthetic text only. Grant Accessibility and app/browser metadata for this invocation.

1. Invoke OpenLess in **Ask anything**. Compare the detected [scene](../../../../../crates/adapters-desktop/tests/browser_scene.rs) with the real AX roles. Check the original page, selection permission on and off, and absence of the background marker.
2. Compare the fake address field with the native toolbar in English and Simplified Chinese. The page field must stay web input. Record ambiguous structures as unsupported. Skip insertion and submission.
3. Try a protected field, then revoke Accessibility. Check that Ask receives no field value or page reference and ordinary dictation remains available.
4. Switch tabs and back during capture. Repeat with another window, app, field, query and fragment. Revoke and restore each grant during a read. A stale reference must stay discarded until a new invocation.
5. Check Cursor and Orca against a same-named process with a different bundle ID. Check purpose and style separately.

Record the build, app version, bundle ID, roles, field names and pass/fail only. Keep URLs, handles, tokens and text out of logs. Stop the loopback server.
