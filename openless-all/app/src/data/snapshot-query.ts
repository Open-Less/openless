export interface QuerySnapshot<T> {
  data: T | null;
  loading: boolean;
  error: unknown;
}

export class SnapshotQuery<T> {
  private snapshot: QuerySnapshot<T>;
  private subscribers = new Set<() => void>();
  private wanted = 0;
  private published = 0;
  private stale = false;
  private visibilityListenerAttached = false;
  private running: Promise<QuerySnapshot<T>> | null = null;

  constructor(
    private readonly read: () => Promise<T>,
    private readonly beforeRead: () => Promise<void>,
    private readonly hydration: { initialData?: T | null; remember?: (data: T) => void } = {},
    private readonly shouldRead: () => boolean = () => true,
  ) {
    this.snapshot = { data: hydration.initialData ?? null, loading: true, error: null };
  }

  getSnapshot = (): QuerySnapshot<T> => this.snapshot;

  subscribe = (listener: () => void): (() => void) => {
    this.subscribers.add(listener);
    if (this.wanted === 0) {
      void this.refresh();
    } else if (this.stale && !this.isHiddenDocument()) {
      this.stale = false;
      void this.refresh();
    }
    return () => {
      this.subscribers.delete(listener);
    };
  };

  load = (): Promise<QuerySnapshot<T>> => {
    if (this.running) return this.running;
    if (this.wanted === 0 || (this.stale && !this.isHiddenDocument())) {
      this.stale = false;
      return this.refresh();
    }
    return Promise.resolve(this.snapshot);
  };

  refresh = (): Promise<QuerySnapshot<T>> => {
    this.stale = false;
    this.wanted++;
    return this.run();
  };

  invalidate(): void {
    if (this.wanted === 0) return;
    // Do not fire IPC fetches from a hidden tray window; defer until visible.
    if (this.isHiddenDocument()) {
      this.stale = true;
      this.attachVisibilityResume();
      return;
    }
    void this.refresh();
  }

  private isHiddenDocument(): boolean {
    return typeof document !== 'undefined' && document.visibilityState === 'hidden';
  }

  private attachVisibilityResume(): void {
    if (this.visibilityListenerAttached || typeof document === 'undefined') return;
    this.visibilityListenerAttached = true;
    const onVisibilityChange = () => {
      if (document.visibilityState !== 'visible') return;
      document.removeEventListener('visibilitychange', onVisibilityChange);
      this.visibilityListenerAttached = false;
      if (this.stale && this.wanted > 0) {
        this.stale = false;
        void this.refresh();
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
  }

  private publish(snapshot: QuerySnapshot<T>): void {
    this.snapshot = snapshot;
    for (const subscriber of this.subscribers) subscriber();
  }

  private run(): Promise<QuerySnapshot<T>> {
    this.running ??= Promise.resolve().then(async () => {
      try {
        while (this.published !== this.wanted) {
          if (!this.shouldRead()) break;
          if (!this.snapshot.loading) {
            this.publish({ ...this.snapshot, loading: true, error: null });
          }
          let generation = this.wanted;
          try {
            await this.beforeRead();
            if (!this.shouldRead()) break;
            generation = this.wanted;
            const data = await this.read();
            if (generation !== this.wanted) continue;
            this.published = generation;
            this.hydration.remember?.(data);
            this.publish({ data, loading: false, error: null });
          } catch (error) {
            if (generation !== this.wanted) continue;
            this.published = generation;
            this.publish({ ...this.snapshot, loading: false, error });
          }
        }
        return this.snapshot;
      } finally {
        this.running = null;
      }
    });
    return this.running;
  }
}
