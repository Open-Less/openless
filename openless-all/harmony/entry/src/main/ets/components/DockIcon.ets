import { Nav } from './Nav';

/** Wireframe Kubai layers, in a 24-unit viewport. Each tap replays only its own parts. */
@Component
export struct DockIcon {
  @Prop tab: string;
  @Prop ink: Resource;
  @Prop @Watch('play') tap: string;
  @State private first: number = 0;
  @State private second: number = 0;
  @State private third: number = 0;

  private play(): void {
    if (!this.tap.startsWith(this.tab + ':')) return;
    if (this.tab === Nav.OVERVIEW) {
      this.bar(0);
      this.bar(1);
      this.bar(2);
    } else if (this.tab === Nav.VOCAB) {
      this.leaf(0);
      this.leaf(1);
    } else if (this.tab === Nav.STYLE) {
      this.getUIContext().keyframeAnimateTo({}, [
        { duration: 120, event: () => { this.first = -0.18; this.second = 0.3; } },
        { duration: 140, event: () => { this.first = 0.05; this.second = -0.4; } },
        { duration: 120, event: () => { this.first = 0; this.second = 0; } }
      ]);
    } else {
      this.getUIContext().keyframeAnimateTo({}, [
        { duration: 170, event: () => { this.first = 7.7; } },
        { duration: 90, event: () => { this.first = 7.7; } },
        { duration: 210, event: () => { this.first = 0; } }
      ]);
    }
  }

  private setPart(index: number, value: number): void {
    if (index === 0) this.first = value;
    else if (index === 1) this.second = value;
    else this.third = value;
  }

  private bar(index: number): void {
    this.getUIContext().keyframeAnimateTo({ delay: index * 70 }, [
      { duration: 110, event: () => this.setPart(index, -0.85) },
      { duration: 180, event: () => this.setPart(index, 0.06) },
      { duration: 130, event: () => this.setPart(index, 0) }
    ]);
  }

  private leaf(index: number): void {
    this.getUIContext().keyframeAnimateTo({ delay: index * 220 }, [
      { duration: 280, event: () => this.setPart(index, 1) },
      { duration: 280, event: () => this.setPart(index, 2) },
      { duration: 0, event: () => this.setPart(index, 0) }
    ]);
  }

  @Builder
  line(commands: string) {
    Shape() {
      Path().commands(commands).fill(Color.Transparent).stroke(this.ink).strokeWidth(1.85)
        .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
    }.width(24).height(24).viewPort({ x: 0, y: 0, width: 24, height: 24 })
  }

  @Builder
  page(progress: number) {
    Stack() {
      this.line('M12 9Q13 6 16 6H21V17H16Q13 17 12 20Z')
    }.scale({ x: 1 - progress, y: 1 + 0.32 * (1 - Math.abs(1 - progress)) })
      .opacity(progress === 0 ? 0 : 1)
  }

  @Builder
  columnBar(x: number, height: number, delta: number) {
    Stack() {}.width(2).height(height).backgroundColor(this.ink)
      .position({ x: x - 1, y: 17 - height }).scale({ x: 1, y: 1 + delta, centerY: '100%' })
  }

  @Builder
  slider(x: number, y: number) {
    Row({ space: 1 }) {
      Stack() {}.height(1.85).width(x - 7.5).backgroundColor(this.ink)
      Stack() {}.width(7).height(7).borderRadius(3.5).borderWidth(1.85).borderColor(this.ink)
      Stack() {}.height(1.85).layoutWeight(1).backgroundColor(this.ink)
    }.width(18).position({ x: 3, y: y - 3.5 })
  }

  build() {
    Stack() {
      if (this.tab === Nav.OVERVIEW) {
        this.line('M4 20H20')
        this.columnBar(7, 4, this.first)
        this.columnBar(12, 9, this.second)
        this.columnBar(17, 14, this.third)
      } else if (this.tab === Nav.VOCAB) {
        this.line('M12 9Q11 6 8 6H3V17H8Q11 17 12 20V9Q13 6 16 6H21V17H16Q13 17 12 20')
        this.page(this.first)
        this.page(this.second)
      } else if (this.tab === Nav.STYLE) {
        Stack() {
          this.line('M11 5Q12.5 11.5 19 13Q12.5 14.5 11 21Q9.5 14.5 3 13Q9.5 11.5 11 5Z')
        }.scale({ x: 1 + this.first, y: 1 + this.first, centerX: 11, centerY: 13 })
        Stack() {
          this.line('M19 2V8M16 5H22')
        }.scale({ x: 1 + this.second, y: 1 + this.second, centerX: 19, centerY: 5 })
      } else {
        this.slider(16 - this.first, 7)
        this.slider(8 + this.first, 17)
      }
    }.width(24).height(24).accessibilityLevel('no-hide-descendants')
  }
}
