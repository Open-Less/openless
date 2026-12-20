import { useMemo } from 'react';
import { useActivityApps } from '../../data/history';

export function useActivityAppRanking(year: number) {
  const apps = useActivityApps(year);
  const rows = useMemo(
    () =>
      apps.data?.status === 'available'
        ? [...apps.data.rows]
            .sort(([, left], [, right]) => right - left)
            .slice(0, 5)
            .map(([name, count]) => ({ name, count }))
        : [],
    [apps.data],
  );
  return {
    rows: rows.map((row) => ({ ...row, icon: undefined })),
    loadFailed: apps.error !== null,
    unsupported: apps.data?.status === 'unsupported',
  };
}
