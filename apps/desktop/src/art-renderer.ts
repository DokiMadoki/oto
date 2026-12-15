import { ArtThemeId, drawOtoMark } from './brand';

export type RenderPhase = 'idle' | 'recording' | 'processing';

interface Mote {
  x: number;
  y: number;
  r: number;
  s: number;
  p: number;
}

interface Ripple {
  x: number;
  y: number;
  r: number;
  maxR: number;
  alpha: number;
}

export class ArtSceneState {
  smoothEnergy = 0.06;
  private motes: Mote[];
  private stars: Array<{ x: number; y: number; r: number; p: number }>;
  private ripples: Ripple[] = [];
  private lastRippleAt = 0;

  constructor() {
    this.motes = Array.from({ length: 28 }, (_, i) => ({
      x: (i * 43 + 11) % 94 + 3,
      y: (i * 31 + 7) % 90 + 5,
      r: 0.9 + (i % 3) * 0.65,
      s: 0.04 + (i % 4) * 0.025,
      p: i * 0.8,
    }));
    this.stars = Array.from({ length: 34 }, (_, i) => ({
      x: (i * 61 + 17) % 96 + 2,
      y: (i * 29 + 5) % 68 + 3,
      r: 0.65 + (i % 3) * 0.35,
      p: i * 1.1,
    }));
  }

  updateEnergy(targetLevel: number, phase: RenderPhase, now: number): number {
    let desired = 0.06;
    if (phase === 'recording') {
      desired = Math.max(0.14, Math.min(1, targetLevel * 1.15 + 0.14));
    } else if (phase === 'processing') {
      desired = 0.25 + 0.12 * Math.sin(now / 260);
    }
    this.smoothEnergy += (desired - this.smoothEnergy) * 0.24;
    return this.smoothEnergy;
  }

  drawConsole(
    canvas: HTMLCanvasElement,
    theme: ArtThemeId,
    phase: RenderPhase,
    energy: number,
    now: number
  ): void {
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    const targetW = Math.round(w * dpr);
    const targetH = Math.round(h * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }
    const g = canvas.getContext('2d');
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);

    const t = now / 1000;
    if (theme === 'moonlit-engawa') {
      this.drawMoonlitConsole(g, w, h, phase, energy, t, now);
    } else if (theme === 'august-sky') {
      this.drawAugustConsole(g, w, h, phase, energy, t);
    } else {
      this.drawClassroomDuskConsole(g, w, h, phase, energy, t);
    }
  }

  private drawSoftCloudStreak(
    g: CanvasRenderingContext2D,
    x: number,
    y: number,
    rx: number,
    ry: number,
    rot: number,
    coreColor: string,
    edgeColor: string
  ): void {
    g.save();
    g.translate(x, y);
    g.rotate(rot);
    g.scale(rx, ry);
    const grad = g.createRadialGradient(0, 0, 0.05, 0, 0, 1);
    grad.addColorStop(0, coreColor);
    grad.addColorStop(0.55, coreColor);
    grad.addColorStop(1, edgeColor);
    g.fillStyle = grad;
    g.beginPath();
    g.arc(0, 0, 1, 0, Math.PI * 2);
    g.fill();
    g.restore();
  }

  private drawMoonlitConsole(
    g: CanvasRenderingContext2D,
    w: number,
    h: number,
    phase: RenderPhase,
    energy: number,
    t: number,
    now: number
  ): void {
    const isActive = phase !== 'idle';

    // Deep midnight indigo-slate sky
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, '#090d16');
    sky.addColorStop(0.54, '#121a29');
    sky.addColorStop(0.80, '#1c2738');
    sky.addColorStop(1, '#101622');
    g.fillStyle = sky;
    g.fillRect(0, 0, w, h);

    // Subtle twinkling stars
    for (const s of this.stars) {
      const tw = 0.20 + 0.45 * (0.5 + 0.5 * Math.sin(t * 1.9 + s.p));
      g.fillStyle = `rgba(220, 234, 252, ${tw.toFixed(2)})`;
      g.beginPath();
      g.arc((s.x / 100) * w, (s.y / 100) * h, s.r, 0, Math.PI * 2);
      g.fill();
    }

    // Soft feathered moonlit cloud wisps
    [
      [0.34, 0.24, w * 0.20, 18, -0.04],
      [0.58, 0.35, w * 0.24, 22, -0.02],
      [0.24, 0.48, w * 0.17, 16, -0.05],
    ].forEach(([cx, cy, rx, ry, rot], idx) => {
      this.drawSoftCloudStreak(
        g,
        cx * w + Math.sin(t * 0.14 + idx) * 6,
        cy * h,
        rx,
        ry,
        rot,
        'rgba(182, 206, 232, 0.10)',
        'rgba(182, 206, 232, 0)'
      );
    });

    // Luminous full moon with soft multi-ring silver-gold halo & craters
    const mx = w * 0.77;
    const my = h * 0.28;
    const moonHalo = g.createRadialGradient(mx, my, 16, mx, my, 135);
    moonHalo.addColorStop(0, 'rgba(252, 244, 224, 0.42)');
    moonHalo.addColorStop(0.32, 'rgba(229, 181, 103, 0.14)');
    moonHalo.addColorStop(1, 'rgba(229, 181, 103, 0)');
    g.fillStyle = moonHalo;
    g.fillRect(0, 0, w, h);

    // Diagonal moonbeam haze toward garden pond
    const beam = g.createLinearGradient(mx, my, w * 0.54, h * 0.88);
    beam.addColorStop(0, 'rgba(235, 228, 210, 0.10)');
    beam.addColorStop(1, 'rgba(235, 228, 210, 0)');
    g.fillStyle = beam;
    g.beginPath();
    g.moveTo(mx - 22, my);
    g.lineTo(mx + 22, my);
    g.lineTo(w * 0.68, h * 0.85);
    g.lineTo(w * 0.44, h * 0.85);
    g.closePath();
    g.fill();

    g.fillStyle = 'rgba(252, 246, 228, 0.90)';
    g.beginPath();
    g.arc(mx, my, 21, 0, Math.PI * 2);
    g.fill();
    // Subtle moon maria craters
    g.fillStyle = 'rgba(182, 174, 158, 0.24)';
    g.beginPath();
    g.arc(mx - 6, my - 3, 5.5, 0, Math.PI * 2);
    g.arc(mx + 5, my + 5, 4.2, 0, Math.PI * 2);
    g.arc(mx + 3, my - 8, 3, 0, Math.PI * 2);
    g.fill();

    // Traditional wooden engawa eaves overhang along upper right + swaying chochin lantern
    g.fillStyle = 'rgba(12, 13, 18, 0.84)';
    g.beginPath();
    g.moveTo(w * 0.62, 0);
    g.lineTo(w, 0);
    g.lineTo(w, 34);
    g.lineTo(w * 0.66, 16);
    g.closePath();
    g.fill();
    g.strokeStyle = 'rgba(229, 181, 103, 0.25)';
    g.lineWidth = 1.2;
    g.beginPath();
    g.moveTo(w * 0.66, 16);
    g.lineTo(w, 34);
    g.stroke();

    const lx = w * 0.69 + Math.sin(t * (isActive ? 2.4 : 1.1)) * 2;
    const ly = 44;
    g.strokeStyle = 'rgba(229, 181, 103, 0.45)';
    g.lineWidth = 1.2;
    g.beginPath();
    g.moveTo(w * 0.69, 18);
    g.lineTo(lx, ly - 10);
    g.stroke();

    const lanternGlow = g.createRadialGradient(lx, ly, 3, lx, ly, 48);
    lanternGlow.addColorStop(0, 'rgba(255, 208, 124, 0.56)');
    lanternGlow.addColorStop(0.45, 'rgba(229, 162, 72, 0.16)');
    lanternGlow.addColorStop(1, 'rgba(229, 162, 72, 0)');
    g.fillStyle = lanternGlow;
    g.beginPath();
    g.arc(lx, ly, 48, 0, Math.PI * 2);
    g.fill();

    g.fillStyle = '#f5bc66';
    g.beginPath();
    g.ellipse(lx, ly, 7.5, 11, 0, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = '#14151c';
    g.fillRect(lx - 5, ly - 12, 10, 2.5);
    g.fillRect(lx - 5, ly + 10, 10, 2.5);

    // Silhouetted bamboo stalks & pointed bamboo leaves on right edge
    g.strokeStyle = 'rgba(8, 10, 14, 0.78)';
    g.lineCap = 'round';
    g.lineWidth = 3.2;
    g.beginPath();
    g.moveTo(w * 0.90, h * 0.80);
    g.quadraticCurveTo(w * 0.88, h * 0.44, w * 0.92, 22);
    g.moveTo(w * 0.95, h * 0.80);
    g.quadraticCurveTo(w * 0.93, h * 0.52, w * 0.97, 36);
    g.stroke();

    // Cool silver moon rim along bamboo stalk
    g.strokeStyle = 'rgba(210, 228, 248, 0.22)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(w * 0.90 - 1.5, h * 0.78);
    g.quadraticCurveTo(w * 0.88 - 1.5, h * 0.44, w * 0.92 - 1.5, 24);
    g.stroke();

    // Pointed bamboo leaf clusters
    g.fillStyle = 'rgba(10, 12, 17, 0.82)';
    [
      [0.91, 0.24, -0.5],
      [0.88, 0.27, -0.9],
      [0.93, 0.38, 0.4],
      [0.89, 0.44, -0.7],
      [0.95, 0.50, 0.6],
    ].forEach(([bx, by, ang], idx) => {
      const sway = Math.sin(t * 1.3 + idx) * 0.05;
      g.save();
      g.translate(bx * w, by * h);
      g.rotate(ang + sway);
      g.beginPath();
      g.ellipse(0, 0, 16, 3.2, 0, 0, Math.PI * 2);
      g.fill();
      g.restore();
    });

    // Quiet garden pond water strip at bottom reflecting silver moonlight & lantern gold
    const pondTop = h * 0.79;
    const pond = g.createLinearGradient(0, pondTop, 0, h);
    pond.addColorStop(0, 'rgba(14, 21, 34, 0.85)');
    pond.addColorStop(1, 'rgba(8, 12, 20, 0.96)');
    g.fillStyle = pond;
    g.fillRect(0, pondTop, w, h - pondTop);
    g.strokeStyle = 'rgba(229, 181, 103, 0.18)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(0, pondTop);
    g.lineTo(w, pondTop);
    g.stroke();

    for (let r = 0; r < 5; r++) {
      const ry = pondTop + 6 + r * 7;
      const rw = 26 + ((r * 13) % 24);
      const rx = mx - rw * 0.5 + Math.sin(t * 1.4 + r) * 8;
      g.fillStyle = `rgba(244, 236, 214, ${(0.24 - r * 0.035).toFixed(2)})`;
      g.fillRect(rx, ry, rw, 1.4);
    }

    // Concentric expanding moonlit pond ripples
    const interval = phase === 'recording' ? 320 : phase === 'processing' ? 520 : 1550;
    if (now - this.lastRippleAt > interval) {
      this.lastRippleAt = now;
      this.ripples.push({
        x: w * 0.72,
        y: h * 0.88,
        r: 4,
        maxR: isActive ? 58 + energy * 45 : 38,
        alpha: isActive ? 0.52 : 0.24,
      });
    }
    for (let i = this.ripples.length - 1; i >= 0; i--) {
      const rp = this.ripples[i];
      rp.r += isActive ? 1.1 : 0.45;
      rp.alpha *= 0.976;
      if (rp.r > rp.maxR || rp.alpha < 0.02) {
        this.ripples.splice(i, 1);
        continue;
      }
      g.strokeStyle = `rgba(229, 181, 103, ${rp.alpha.toFixed(2)})`;
      g.lineWidth = 1.25;
      g.beginPath();
      g.ellipse(rp.x, rp.y, rp.r, rp.r * 0.34, 0, 0, Math.PI * 2);
      g.stroke();
    }

    // Layered depth-of-field golden fireflies (hotaru)
    for (const m of this.motes) {
      const px = ((m.x + Math.sin(t * 0.55 + m.p) * 3.5) / 100) * w;
      const py = ((m.y + Math.cos(t * 0.45 + m.p) * 3.5) / 100) * h;
      const glow = 0.22 + 0.42 * (0.5 + 0.5 * Math.sin(t * 2.1 + m.p));
      const rad = m.r * (isActive ? 1 + energy * 0.65 : 1);
      g.fillStyle = `rgba(229, 181, 103, ${(glow * 0.55).toFixed(2)})`;
      g.beginPath();
      g.arc(px, py, rad * 2.6, 0, Math.PI * 2);
      g.fill();
      g.fillStyle = `rgba(255, 245, 206, ${Math.min(0.95, glow + 0.28).toFixed(2)})`;
      g.beginPath();
      g.arc(px, py, rad * 0.85, 0, Math.PI * 2);
      g.fill();
    }

    // Dual golden-silver wave ribbon when active
    if (isActive) {
      for (let strand = 0; strand < 2; strand++) {
        g.beginPath();
        const amp = (strand === 0 ? 14 : 8.5) * energy;
        const spd = strand === 0 ? 6.2 : -4.6;
        for (let x = 0; x <= w; x += 5) {
          const env = Math.sin((x / w) * Math.PI);
          const y = h * 0.77 + Math.sin(x * (0.019 + strand * 0.008) + t * spd) * amp * env;
          if (x === 0) g.moveTo(x, y);
          else g.lineTo(x, y);
        }
        g.strokeStyle =
          strand === 0 ? 'rgba(229, 181, 103, 0.85)' : 'rgba(158, 197, 214, 0.60)';
        g.lineWidth = strand === 0 ? 2 : 1.2;
        g.stroke();
      }
    }
  }

  private drawAugustConsole(
    g: CanvasRenderingContext2D,
    w: number,
    h: number,
    phase: RenderPhase,
    energy: number,
    t: number
  ): void {
    const isActive = phase !== 'idle';

    // Radiant Makoto Shinkai summer azure gradient
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, '#1452a8');
    sky.addColorStop(0.36, '#2e82d8');
    sky.addColorStop(0.72, '#7bc5f7');
    sky.addColorStop(1, '#dff3ff');
    g.fillStyle = sky;
    g.fillRect(0, 0, w, h);

    // Upper-right bright summer sun bloom
    const sun = g.createRadialGradient(w * 0.78, h * 0.18, 8, w * 0.78, h * 0.18, 165);
    sun.addColorStop(0, 'rgba(255, 255, 248, 0.82)');
    sun.addColorStop(0.35, 'rgba(232, 246, 255, 0.30)');
    sun.addColorStop(1, 'rgba(232, 246, 255, 0)');
    g.fillStyle = sun;
    g.fillRect(0, 0, w, h);

    // High wispy cirrus streaks + diagonal white airplane contrail
    g.strokeStyle = 'rgba(255, 255, 255, 0.30)';
    g.lineWidth = 1.6;
    g.beginPath();
    g.moveTo(w * 0.14, h * 0.16);
    g.lineTo(w * 0.62, h * 0.04);
    g.stroke();

    g.fillStyle = 'rgba(255, 255, 255, 0.18)';
    g.beginPath();
    g.ellipse(w * 0.42, h * 0.18, 95, 7, -0.06, 0, Math.PI * 2);
    g.fill();

    // Sculpted towering cumulonimbus thunderhead (nyudogumo)
    const lobes: Array<[number, number, number]> = [
      [0.62, 0.46, 44],
      [0.70, 0.38, 52],
      [0.79, 0.46, 46],
      [0.54, 0.62, 48],
      [0.66, 0.58, 58],
      [0.78, 0.62, 54],
      [0.88, 0.68, 48],
      [0.20, 0.84, 52],
      [0.34, 0.78, 60],
      [0.48, 0.82, 56],
      [0.64, 0.80, 62],
      [0.82, 0.82, 64],
      [0.95, 0.88, 48],
    ];
    // Cool periwinkle-blue shadow base
    g.fillStyle = 'rgba(116, 162, 214, 0.56)';
    for (const [cx, cy, r] of lobes) {
      const drift = Math.sin(t * 0.16 + cx * 4) * 3;
      g.beginPath();
      g.arc(cx * w + drift + 4, cy * h + 7, r, 0, Math.PI * 2);
      g.fill();
    }
    // Mid sunlit cloud volume
    g.fillStyle = 'rgba(228, 242, 255, 0.92)';
    for (const [cx, cy, r] of lobes) {
      const drift = Math.sin(t * 0.16 + cx * 4) * 3;
      g.beginPath();
      g.arc(cx * w + drift + 1, cy * h + 2, r * 0.96, 0, Math.PI * 2);
      g.fill();
    }
    // Bright pure-white sunlit cauliflower crests
    g.fillStyle = 'rgba(255, 255, 255, 0.96)';
    for (const [cx, cy, r] of lobes) {
      const drift = Math.sin(t * 0.16 + cx * 4) * 3;
      g.beginPath();
      g.arc(cx * w + drift - 3, cy * h - 4, r * 0.84, 0, Math.PI * 2);
      g.fill();
    }

    // Subtle hazy summer hillside & distant town rooftops along bottom horizon
    g.fillStyle = 'rgba(24, 58, 102, 0.22)';
    g.beginPath();
    g.moveTo(0, h);
    g.lineTo(0, h * 0.92);
    g.quadraticCurveTo(w * 0.35, h * 0.87, w * 0.65, h * 0.92);
    g.lineTo(w * 0.72, h * 0.88);
    g.lineTo(w * 0.82, h * 0.88);
    g.lineTo(w * 0.84, h * 0.92);
    g.lineTo(w, h * 0.90);
    g.lineTo(w, h);
    g.closePath();
    g.fill();

    // Detailed Japanese utility pole (denchu) with double crossarms, insulators & transformer drum
    const poleX = w * 0.90;
    g.fillStyle = 'rgba(15, 34, 61, 0.84)';
    g.fillRect(poleX - 3, 12, 6, h - 12);
    // Sunlit edge on utility pole
    g.fillStyle = 'rgba(218, 238, 255, 0.45)';
    g.fillRect(poleX - 3, 12, 1.5, h - 12);

    // Crossarms
    g.fillStyle = 'rgba(15, 34, 61, 0.84)';
    g.fillRect(poleX - 24, 30, 44, 3.5);
    g.fillRect(poleX - 18, 52, 34, 3.2);
    // Ceramic insulators
    [-20, -10, 12, 16].forEach((ox) => {
      g.fillStyle = '#d9ecff';
      g.fillRect(poleX + ox - 1.5, 26, 3, 5);
    });
    // Cylindrical transformer drum
    g.fillStyle = 'rgba(22, 46, 80, 0.86)';
    g.fillRect(poleX + 4, 66, 13, 20);

    // 4 catenary singing powerlines vibrating dynamically when active
    const wires = [
      { y1: 36, y2: 29, x2: poleX - 20, p: 0 },
      { y1: 48, y2: 29, x2: poleX + 12, p: 1.4 },
      { y1: 64, y2: 52, x2: poleX - 16, p: 2.6 },
      { y1: 82, y2: 52, x2: poleX + 10, p: 3.9 },
    ];
    for (const wire of wires) {
      g.beginPath();
      for (let x = 0; x <= wire.x2; x += 5) {
        const u = x / wire.x2;
        const sag = Math.sin(u * Math.PI) * 20;
        const vib = isActive
          ? Math.sin(u * Math.PI * 3) * Math.sin(t * 15 + wire.p) * 8.5 * energy
          : Math.sin(u * Math.PI) * Math.sin(t * 1.8 + wire.p) * 1.1;
        const y = wire.y1 * (1 - u) + wire.y2 * u + sag + vib;
        if (x === 0) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.strokeStyle = isActive ? 'rgba(15, 34, 61, 0.84)' : 'rgba(15, 34, 61, 0.42)';
      g.lineWidth = 1.35;
      g.stroke();
    }

    // Tiny gliding summer swifts & sunlit bokeh dust motes
    g.strokeStyle = 'rgba(15, 34, 61, 0.56)';
    g.lineWidth = 1.3;
    [
      [0.50, 0.24, 0],
      [0.56, 0.20, 1.5],
    ].forEach(([bx, by, ph]) => {
      const x = bx * w + Math.sin(t * 0.4 + ph) * 6;
      const y = by * h + Math.cos(t * 0.5 + ph) * 3;
      const flap = Math.sin(t * 4.5 + ph) * 2;
      g.beginPath();
      g.moveTo(x - 5.5, y - flap);
      g.quadraticCurveTo(x - 1.5, y - 3, x, y);
      g.quadraticCurveTo(x + 1.5, y - 3, x + 5.5, y - flap);
      g.stroke();
    });

    for (const m of this.motes) {
      if ((m.r * 10) % 2 > 1) continue;
      const px = (m.x / 100) * w;
      const py = ((m.y + Math.sin(t + m.p) * 2) / 100) * h;
      g.fillStyle = 'rgba(255, 255, 255, 0.28)';
      g.beginPath();
      g.arc(px, py, m.r, 0, Math.PI * 2);
      g.fill();
    }
  }

  private drawClassroomDuskConsole(
    g: CanvasRenderingContext2D,
    w: number,
    h: number,
    phase: RenderPhase,
    energy: number,
    t: number
  ): void {
    const isActive = phase !== 'idle';

    // 1. Multi-stop molten sunset sky (Dim Classroom Dusk)
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, '#5e1d26');
    sky.addColorStop(0.38, '#bd4028');
    sky.addColorStop(0.72, '#ed8339');
    sky.addColorStop(1, '#ffcb78');
    g.fillStyle = sky;
    g.fillRect(0, 0, w, h);

    // 2. Sweeping feathered sunset cloud banks (upper dusk wisps + warm molten underglow)
    const sunsetBanks: Array<[number, number, number, number, number, string, string]> = [
      [0.24, 0.28, w * 0.24, 26, -0.04, 'rgba(92, 24, 30, 0.36)', 'rgba(92, 24, 30, 0)'],
      [0.27, 0.31, w * 0.20, 16, -0.04, 'rgba(255, 190, 108, 0.30)', 'rgba(255, 190, 108, 0)'],
      [0.54, 0.18, w * 0.28, 28, -0.02, 'rgba(98, 26, 32, 0.34)', 'rgba(98, 26, 32, 0)'],
      [0.57, 0.21, w * 0.23, 16, -0.02, 'rgba(255, 196, 118, 0.28)', 'rgba(255, 196, 118, 0)'],
      [0.82, 0.36, w * 0.24, 24, 0.03, 'rgba(104, 30, 34, 0.30)', 'rgba(104, 30, 34, 0)'],
      [0.80, 0.39, w * 0.20, 14, 0.03, 'rgba(255, 206, 128, 0.34)', 'rgba(255, 206, 128, 0)'],
      [0.44, 0.54, w * 0.34, 30, -0.01, 'rgba(255, 186, 104, 0.22)', 'rgba(255, 186, 104, 0)'],
    ];
    sunsetBanks.forEach(([cx, cy, rx, ry, rot, core, edge], idx) => {
      const drift = Math.sin(t * 0.16 + idx * 0.85) * 6;
      this.drawSoftCloudStreak(g, cx * w + drift, cy * h, rx, ry, rot, core, edge);
    });

    // Soft glowing horizon mist band
    const horizonMist = g.createLinearGradient(0, h * 0.56, 0, h * 0.90);
    horizonMist.addColorStop(0, 'rgba(255, 210, 134, 0)');
    horizonMist.addColorStop(0.55, 'rgba(255, 210, 134, 0.20)');
    horizonMist.addColorStop(1, 'rgba(255, 210, 134, 0)');
    g.fillStyle = horizonMist;
    g.fillRect(0, h * 0.56, w, h * 0.34);

    // 3. Blazing low sun + soft anamorphic lens flare + evening birds
    const sunX = w * 0.72;
    const sunY = h * 0.62;
    const solarBloom = g.createRadialGradient(sunX, sunY, 8, sunX, sunY, 175);
    solarBloom.addColorStop(0, 'rgba(255, 253, 228, 0.96)');
    solarBloom.addColorStop(0.22, 'rgba(255, 218, 128, 0.60)');
    solarBloom.addColorStop(0.55, 'rgba(245, 138, 52, 0.22)');
    solarBloom.addColorStop(1, 'rgba(245, 138, 52, 0)');
    g.fillStyle = solarBloom;
    g.fillRect(0, 0, w, h);

    g.fillStyle = 'rgba(255, 254, 236, 0.95)';
    g.beginPath();
    g.arc(sunX, sunY, 20, 0, Math.PI * 2);
    g.fill();

    const flare = g.createLinearGradient(sunX - 180, sunY, sunX + 140, sunY);
    flare.addColorStop(0, 'rgba(255, 236, 176, 0)');
    flare.addColorStop(0.55, 'rgba(255, 236, 176, 0.30)');
    flare.addColorStop(1, 'rgba(255, 236, 176, 0)');
    g.fillStyle = flare;
    g.fillRect(sunX - 180, sunY - 2, 320, 4);

    g.strokeStyle = 'rgba(24, 12, 11, 0.85)';
    g.lineWidth = 1.4;
    [
      [0.46, 0.30, 0],
      [0.51, 0.26, 1.4],
      [0.55, 0.32, 2.5],
    ].forEach(([bx, by, ph]) => {
      const x = bx * w + Math.sin(t * 0.35 + ph) * 6;
      const y = by * h + Math.cos(t * 0.45 + ph) * 2.5;
      const flap = Math.sin(t * 4.2 + ph) * 2.2;
      g.beginPath();
      g.moveTo(x - 6, y - flap);
      g.quadraticCurveTo(x - 2, y - 3, x, y);
      g.quadraticCurveTo(x + 2, y - 3, x + 6, y - flap);
      g.stroke();
    });

    // 4. Distant campus skyline & sagging powerlines outside window
    g.fillStyle = 'rgba(34, 14, 14, 0.72)';
    g.beginPath();
    g.moveTo(0, h * 0.88);
    g.lineTo(w * 0.38, h * 0.88);
    g.lineTo(w * 0.42, h * 0.80);
    g.lineTo(w * 0.56, h * 0.80);
    g.lineTo(w * 0.59, h * 0.85);
    g.lineTo(w * 0.74, h * 0.85);
    g.lineTo(w * 0.81, h * 0.76);
    g.lineTo(w * 0.88, h * 0.85);
    g.lineTo(w, h * 0.85);
    g.lineTo(w, h);
    g.lineTo(0, h);
    g.closePath();
    g.fill();

    const poleX = w * 0.92;
    g.strokeStyle = 'rgba(42, 16, 14, 0.58)';
    g.lineWidth = 3;
    g.beginPath();
    g.moveTo(poleX, h * 0.86);
    g.lineTo(poleX, 18);
    g.moveTo(poleX - 16, 34);
    g.lineTo(poleX + 12, 34);
    g.moveTo(poleX - 12, 52);
    g.lineTo(poleX + 10, 52);
    g.stroke();

    [
      { y1: 42, y2: 34, p: 0 },
      { y1: 64, y2: 52, p: 1.8 },
      { y1: 82, y2: 52, p: 3.1 },
    ].forEach((wire) => {
      g.beginPath();
      for (let x = 0; x <= poleX; x += 6) {
        const u = x / poleX;
        const vib = isActive
          ? Math.sin(u * Math.PI * 3) * Math.sin(t * 14 + wire.p) * 5.5 * energy
          : 0;
        const y = wire.y1 * (1 - u) + wire.y2 * u + Math.sin(u * Math.PI) * 18 + vib;
        if (x === 0) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.strokeStyle = 'rgba(48, 18, 16, 0.36)';
      g.lineWidth = 1.1;
      g.stroke();
    });

    // 5. Volumetric diagonal golden sunbeams
    [
      [0.58, 0.72, 0.22, 0.44, 0.17],
      [0.72, 0.86, 0.38, 0.58, 0.15],
      [0.85, 0.97, 0.56, 0.74, 0.12],
    ].forEach(([xTop1, xTop2, xBot1, xBot2, alpha]) => {
      const bg = g.createLinearGradient(w * xTop1, 0, w * xBot1, h);
      bg.addColorStop(0, `rgba(255, 240, 192, ${alpha})`);
      bg.addColorStop(1, 'rgba(255, 224, 156, 0)');
      g.fillStyle = bg;
      g.beginPath();
      g.moveTo(w * xTop1, 0);
      g.lineTo(w * xTop2, 0);
      g.lineTo(w * xBot2, h);
      g.lineTo(w * xBot1, h);
      g.closePath();
      g.fill();
    });

    // 6. Silhouetted Japanese sliding classroom window (Mado) framing + warm golden rim light
    const frameLeft = w * 0.56;
    const frameMid = w * 0.78;
    const transomY = h * 0.24;
    const sillY = h * 0.87;

    g.fillStyle = 'rgba(24, 12, 11, 0.90)';
    g.fillRect(frameLeft, 0, 7, sillY);
    g.fillRect(frameMid, 0, 7, sillY);
    g.fillRect(w - 8, 0, 8, sillY);
    g.fillRect(frameLeft, transomY, w - frameLeft, 6);
    g.fillRect(frameLeft - 8, sillY, w - frameLeft + 8, h - sillY);

    g.fillStyle = 'rgba(255, 194, 116, 0.68)';
    g.fillRect(frameLeft - 1.5, 0, 1.5, sillY);
    g.fillRect(frameMid - 1.5, 0, 1.5, sillY);
    g.fillRect(frameLeft - 8, sillY - 1.5, w - frameLeft + 8, 1.5);

    g.fillStyle = 'rgba(24, 12, 11, 0.90)';
    g.fillRect(w * 0.85, sillY - 14, 10, 14);
    g.fillStyle = 'rgba(255, 232, 174, 0.45)';
    g.fillRect(w * 0.85 + 2, sillY - 12, 3, 10);

    // 7. 3-Layer billowing translucent sheer curtain on right
    for (let fold = 0; fold < 3; fold++) {
      const startX = w * (0.85 + fold * 0.042);
      const foldPhase = fold * 1.15;
      const speed = isActive ? 3.8 : 1.45;
      const swayBase = isActive ? 8 + energy * 10 : 4.5;

      g.beginPath();
      g.moveTo(w, 0);
      g.lineTo(startX, 0);
      for (let y = 0; y <= sillY; y += 10) {
        const billow =
          Math.sin(y * 0.025 + t * speed + foldPhase) * swayBase -
          Math.sin((y / sillY) * Math.PI) * (10 - fold * 2.5);
        g.lineTo(startX + billow, y);
      }
      g.lineTo(w, sillY);
      g.closePath();

      g.fillStyle =
        fold === 0
          ? 'rgba(255, 240, 214, 0.22)'
          : fold === 1
            ? 'rgba(255, 230, 194, 0.28)'
            : 'rgba(255, 248, 232, 0.34)';
      g.fill();

      g.beginPath();
      g.moveTo(startX, 0);
      for (let y = 0; y <= sillY; y += 10) {
        const billow =
          Math.sin(y * 0.025 + t * speed + foldPhase) * swayBase -
          Math.sin((y / sillY) * Math.PI) * (10 - fold * 2.5);
        g.lineTo(startX + billow, y);
      }
      g.strokeStyle = `rgba(255, 244, 212, ${(0.48 - fold * 0.1).toFixed(2)})`;
      g.lineWidth = 1.4;
      g.stroke();
    }

    // 8. Floating golden classroom dust motes
    for (const m of this.motes) {
      m.y = (m.y - m.s * (isActive ? 1.8 : 1) + 100) % 100;
      const px = ((m.x + Math.sin(t * 0.65 + m.p) * 1.3) / 100) * w;
      const py = (m.y / 100) * h;
      const alpha = 0.22 + 0.42 * (0.5 + 0.5 * Math.sin(t * 2.1 + m.p));
      g.fillStyle = `rgba(255, 246, 214, ${alpha.toFixed(2)})`;
      g.beginPath();
      g.arc(px, py, m.r, 0, Math.PI * 2);
      g.fill();
    }

    // 9. Champagne-gold dual wave ribbon when active
    if (isActive) {
      for (let strand = 0; strand < 2; strand++) {
        g.beginPath();
        const amp = (strand === 0 ? 15 : 9) * energy;
        const spd = strand === 0 ? 7.2 : -5.4;
        for (let x = 0; x <= w; x += 5) {
          const env = Math.sin((x / w) * Math.PI);
          const y = h * 0.79 + Math.sin(x * (0.02 + strand * 0.008) + t * spd) * amp * env;
          if (x === 0) g.moveTo(x, y);
          else g.lineTo(x, y);
        }
        g.strokeStyle =
          strand === 0 ? 'rgba(255, 244, 206, 0.90)' : 'rgba(247, 178, 92, 0.72)';
        g.lineWidth = strand === 0 ? 2.1 : 1.3;
        g.stroke();
      }
    }
  }

  drawPill(
    canvas: HTMLCanvasElement,
    theme: ArtThemeId,
    phase: RenderPhase,
    energy: number,
    now: number,
    timerLabel: string | null = null,
    isMeeting = false
  ): void {
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth || 150;
    const h = 32;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    const g = canvas.getContext('2d');
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);

    const t = now / 1000;
    const isBusy = phase === 'processing';
    const sway = isBusy
      ? Math.sin(t * 3.0) * 0.05
      : Math.sin(t * 5.0) * 0.12 * Math.min(1, energy + 0.15);

    const waveStart = 30;
    const rightReserve = timerLabel ? 36 : 4;
    const waveEnd = Math.max(waveStart + 24, w - rightReserve);

    if (theme === 'moonlit-engawa') {
      g.fillStyle = isMeeting ? '#86efac' : isBusy ? '#9ec5d6' : '#e5b567';
      g.beginPath();
      g.arc(14, 16, 10, 0, Math.PI * 2);
      g.fill();
      drawOtoMark(g, 14, 16, 15, '#171410', sway);

      g.beginPath();
      for (let x = waveStart; x <= waveEnd; x += 2) {
        const u = (x - waveStart) / (waveEnd - waveStart);
        const env = Math.sin(u * Math.PI);
        const amp = isBusy ? 4.2 : 10 * energy;
        const y = 16 + Math.sin(x * 0.14 + t * 5.2) * amp * env;
        if (x === waveStart) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.strokeStyle = isMeeting ? '#86efac' : isBusy ? '#9ec5d6' : '#e5b567';
      g.lineWidth = 1.9;
      g.stroke();
    } else if (theme === 'august-sky') {
      g.fillStyle = isMeeting ? '#059669' : isBusy ? '#58a9e8' : '#1d5fb8';
      g.beginPath();
      g.arc(14, 16, 10, 0, Math.PI * 2);
      g.fill();
      drawOtoMark(g, 14, 16, 15, '#f8fcff', sway);

      g.beginPath();
      for (let x = waveStart; x <= waveEnd; x += 2) {
        const u = (x - waveStart) / (waveEnd - waveStart);
        const amp = isBusy ? 4 : 9.5 * energy;
        const y = 16 + Math.sin(u * Math.PI * 2) * Math.sin(t * 15) * amp;
        if (x === waveStart) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.strokeStyle = isMeeting ? '#059669' : isBusy ? '#46658a' : '#1d5fb8';
      g.lineWidth = 1.9;
      g.stroke();
    } else {
      // Dim Classroom Dusk
      g.fillStyle = isMeeting ? '#6ee7b7' : isBusy ? '#ffd17a' : '#f08843';
      g.beginPath();
      g.arc(14, 16, 10, 0, Math.PI * 2);
      g.fill();
      drawOtoMark(g, 14, 16, 15, '#1b0f0a', sway);

      g.beginPath();
      for (let x = waveStart; x <= waveEnd; x += 2) {
        const u = (x - waveStart) / (waveEnd - waveStart);
        const env = Math.sin(u * Math.PI);
        const amp = isBusy ? 4.5 : 10.5 * energy;
        const y = 16 + Math.sin(x * 0.14 + t * 6.0) * amp * env;
        if (x === waveStart) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.strokeStyle = isMeeting ? '#6ee7b7' : isBusy ? '#ffd17a' : '#f08843';
      g.lineWidth = 2;
      g.stroke();
    }

    if (timerLabel) {
      g.fillStyle =
        theme === 'august-sky' ? '#0f223d' : theme === 'classroom-dusk' ? '#fbf1e6' : '#f4ede1';
      g.font = '600 11px ui-monospace, Consolas, monospace';
      g.textAlign = 'right';
      g.textBaseline = 'middle';
      g.fillText(timerLabel, w - 2, 16.5);
    }
  }

  drawPillToast(canvas: HTMLCanvasElement, theme: ArtThemeId, label: string): void {
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth || 150;
    const h = 32;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    const g = canvas.getContext('2d');
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);

    const badgeBg =
      theme === 'august-sky' ? '#1d5fb8' : theme === 'classroom-dusk' ? '#f08843' : '#e5b567';
    const badgeInk =
      theme === 'august-sky' ? '#f8fcff' : theme === 'classroom-dusk' ? '#1b0f0a' : '#171410';
    const textInk =
      theme === 'august-sky' ? '#0f223d' : theme === 'classroom-dusk' ? '#fbf1e6' : '#f4ede1';

    g.fillStyle = badgeBg;
    g.beginPath();
    g.arc(14, 16, 10, 0, Math.PI * 2);
    g.fill();
    drawOtoMark(g, 14, 16, 15, badgeInk, 0);

    g.fillStyle = textInk;
    g.font = '600 12.5px system-ui, -apple-system, sans-serif';
    g.textAlign = 'center';
    g.textBaseline = 'middle';
    g.fillText(label, Math.round((w + 26) / 2), 16.5, w - 34);
  }
}
