import { SettingsAvatar } from './SettingsAvatar';
import { Api, GithubDeviceFlow } from './Api';

export class LoginSnapshot {
  busy: boolean = false;
  code: string = '';
  uri: string = '';
  remaining: number = 0;
  login: string = '';
  avatarUrl: string = '';
  message: string = '';
}

/** Process-wide polling owner, independent of page mount/unmount and routing.
 * Core keeps the secret in the system Asset vault. Api waits for the vault
 * flush before start returns, so the browser can never outrun persistence.
 */
export class LoginSession {
  private static generation: number = 0;
  private static timer: number = -1;
  private static running: boolean = false;
  private static restoring: boolean = false;
  private static flow: GithubDeviceFlow | null = null;
  private static expiresAt: number = 0;
  private static intervalMs: number = 5000;
  private static avatarUrl: string = '';
  private static account: string = '';

  static snapshot(): LoginSnapshot {
    const state = new LoginSnapshot();
    state.busy = LoginSession.running || LoginSession.flow !== null;
    state.code = LoginSession.flow?.userCode ?? '';
    state.uri = LoginSession.flow?.verificationUri ?? '';
    state.remaining = Math.max(0, Math.ceil((LoginSession.expiresAt - Date.now()) / 1000));
    state.login = LoginSession.account;
    state.avatarUrl = state.login ? LoginSession.avatarUrl : '';
    state.message = state.busy ? '等待浏览器确认授权…' : '';
    return state;
  }

  private static publish(message: string = ''): void {
    const state = LoginSession.snapshot();
    if (message.length > 0) state.message = message;
    AppStorage.setOrCreate('githubLogin', state);
  }

  private static attach(flow: GithubDeviceFlow): void {
    LoginSession.flow = flow;
    LoginSession.expiresAt = Date.now() + (flow.expiresInSecs ?? flow.expiresIn ?? 0) * 1000;
    LoginSession.intervalMs = Math.max(2, flow.intervalSecs ?? flow.interval ?? 5) * 1000;
    LoginSession.publish();
    LoginSession.schedule();
  }

  /** Called after credential hydration, on foreground and when opening accounts. */
  static async resume(): Promise<void> {
    if (LoginSession.restoring || LoginSession.running || LoginSession.flow !== null) return;
    LoginSession.restoring = true;
    const generation = LoginSession.generation;
    try {
      const flow = await Api.githubDeviceFlowResume();
      if (generation === LoginSession.generation && flow !== null) LoginSession.attach(flow);
    } catch (error) {
      LoginSession.publish('恢复登录失败，将在回到前台时重试');
    } finally {
      LoginSession.restoring = false;
    }
  }

  static async start(): Promise<void> {
    if (LoginSession.running || LoginSession.flow !== null || LoginSession.restoring) return;
    const generation = ++LoginSession.generation;
    LoginSession.running = true;
    LoginSession.account = '';
    LoginSession.publish('正在准备 GitHub 登录…');
    try {
      const flow = await Api.githubDeviceFlowStart();
      if (generation !== LoginSession.generation) {
        await Api.githubDeviceFlowCancel(flow.flowId);
        return;
      }
      LoginSession.attach(flow);
      // Show the persisted code first. Only the explicit webpage button may
      // launch the browser; users must have time to copy their authorization code.
      LoginSession.publish('请先复制授权码，再打开 GitHub 授权网页');
    } catch (error) {
      // A failed vault flush must never launch the browser. Clear any native
      // flow left by that failed start, including its queued secret write.
      if (generation === LoginSession.generation) {
        await Api.githubDeviceFlowCancel('').catch(() => {});
        LoginSession.publish('登录准备失败，请重试');
      }
    } finally {
      if (generation === LoginSession.generation) {
        LoginSession.running = false;
        const current = AppStorage.get<LoginSnapshot>('githubLogin');
        LoginSession.publish(current?.message ?? '');
      }
    }
  }

  static signedOut(): void {
    SettingsAvatar.clear();
    AppStorage.setOrCreate('settingsAccountName', '');
    AppStorage.setOrCreate('settingsSignedIn', false);
    AppStorage.setOrCreate('settingsSyncEnabled', false);
    LoginSession.avatarUrl = '';
    LoginSession.account = '';
    LoginSession.publish();
  }

  static async cancel(): Promise<void> {
    LoginSession.generation++;
    if (LoginSession.timer >= 0) clearTimeout(LoginSession.timer);
    LoginSession.timer = -1;
    const id = LoginSession.flow?.flowId ?? '';
    LoginSession.flow = null;
    LoginSession.running = false;
    LoginSession.expiresAt = 0;
    // Empty id maps to cancel-all, including a pending start not yet displayed.
    try {
      await Api.githubDeviceFlowCancel(id);
      LoginSession.publish();
    } catch (error) {
      LoginSession.publish('取消登录未能保存，请重试');
      throw new Error((error as Error).message);
    }
  }

  private static schedule(): void {
    if (LoginSession.timer >= 0) clearTimeout(LoginSession.timer);
    LoginSession.timer = setTimeout(() => {
      LoginSession.timer = -1;
      LoginSession.poll();
    }, Math.min(LoginSession.intervalMs, Math.max(1, LoginSession.expiresAt - Date.now())));
  }

  private static async poll(): Promise<void> {
    const flow = LoginSession.flow;
    if (flow === null) return;
    const generation = LoginSession.generation;
    if (Date.now() >= LoginSession.expiresAt) {
      await LoginSession.cancel().catch(() => {});
      LoginSession.publish('登录已过期，请重试');
      return;
    }
    try {
      const result = await Api.githubDeviceFlowPoll(flow.flowId);
      if (generation !== LoginSession.generation) return;
      if (result.kind === 'authorized') {
        LoginSession.account = result.login ?? 'GitHub';
        LoginSession.avatarUrl = result.avatarUrl || result.avatar_url || '';
        LoginSession.flow = null;
        LoginSession.expiresAt = 0;
        LoginSession.publish('已登录 ' + LoginSession.account);
        AppStorage.setOrCreate('settingsRefreshRequest', (AppStorage.get<number>('settingsRefreshRequest') ?? 0) + 1);
        return;
      }
      if (result.kind === 'error') {
        await LoginSession.cancel();
        LoginSession.publish(result.message ?? '授权未完成，请重试');
        return;
      }
      if (result.kind === 'slowDown') LoginSession.intervalMs += 5000;
    } catch (error) {
      // Network interruption is not cancellation; retain the durable session.
      if (generation !== LoginSession.generation) return;
      LoginSession.publish('网络暂不可用，正在重试授权…');
    }
    if (generation === LoginSession.generation && LoginSession.flow !== null) {
      LoginSession.publish();
      LoginSession.schedule();
    }
  }
}
