-- trace_processor_shell ime.pftrace -q presentation.sql
-- Isolated tap replay only: exclude incomplete, superseded and dropped frames.
-- Do not substitute OL.ime.submitted or a Choreographer callback for display present.
WITH markers AS (
  SELECT s.ts, s.name, t.utid, t.upid FROM slice s
  JOIN thread_track tt ON tt.id = s.track_id JOIN thread t USING (utid)
  JOIN process p USING (upid)
  WHERE p.name = 'com.openless.app' AND s.name GLOB 'OL.ime.*'
), taps AS (
  SELECT ts, upid, utid, lead(ts, 1, ts + 1000000000) OVER (PARTITION BY utid ORDER BY ts) AS stop
  FROM markers WHERE name = 'OL.ime.down'
), stages AS (
  SELECT d.ts, d.upid, d.utid,
    min(CASE WHEN m.name = 'OL.ime.arbitrated' THEN m.ts END) AS arb,
    min(CASE WHEN m.name = 'OL.ime.engine' THEN m.ts END) AS engine,
    min(CASE WHEN m.name = 'OL.ime.bound' THEN m.ts END) AS bound
  FROM taps d JOIN markers m ON m.upid = d.upid AND m.ts BETWEEN d.ts AND d.stop - 1
  GROUP BY d.ts, d.upid, d.utid
), presented AS (
  SELECT s.ts, min(a.ts + a.dur) AS present
  FROM stages s JOIN thread_track tt ON tt.utid = s.utid
  JOIN slice f ON f.track_id = tt.id AND f.name GLOB 'Choreographer#doFrame *'
    AND s.bound BETWEEN f.ts AND f.ts + f.dur
  JOIN actual_frame_timeline_slice a ON a.upid = s.upid
    AND a.surface_frame_token = CAST(substr(f.name, length('Choreographer#doFrame ') + 1) AS INT)
  WHERE s.ts <= s.arb AND s.arb <= s.engine AND s.engine <= s.bound
    AND a.dur > 0 AND a.present_type NOT LIKE '%Dropped%' AND a.ts + a.dur >= s.bound
  GROUP BY s.ts
)
SELECT count(*) AS presented_taps, percentile((present-ts)/1e6,95) AS p95_ms,
       percentile((present-ts)/1e6,99) AS p99_ms FROM presented;
