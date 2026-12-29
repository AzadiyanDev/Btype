import type { OverlayThemeId } from '../shared/types';

export type RGB3 = [number, number, number];

export interface LiquidThemeUniforms {
  colorDeep: RGB3;
  colorMid: RGB3;
  colorBright: RGB3;
  colorCore: RGB3;
  colorSpec: RGB3;
  colorGrain: RGB3;
  colorFresnel: RGB3;
  viscosity: number;
  specPower: number;
  grainBase: number;
}

export interface LiquidThemeMeta {
  id: OverlayThemeId;
  name: string;
  tagline: string;
  swatches: [string, string, string, string];
  specHex: string;
}

function hex(h: string): RGB3 {
  const clean = h.replace('#', '');
  const n = Number.parseInt(clean, 16);
  return [((n >> 16) & 0xff) / 255, ((n >> 8) & 0xff) / 255, (n & 0xff) / 255];
}

export const LIQUID_THEMES: Record<OverlayThemeId, LiquidThemeUniforms> = {
  crimson_liquid: {
    colorDeep: hex('#38000A'),
    colorMid: hex('#9E001C'),
    colorBright: hex('#D90429'),
    colorCore: hex('#FF1E42'),
    colorSpec: hex('#FFE5EC'),
    colorGrain: hex('#FF6B81'),
    colorFresnel: hex('#FF8FA3'),
    viscosity: 0.2,
    specPower: 96.0,
    grainBase: 0.42,
  },
  obsidian_mercury: {
    colorDeep: hex('#090B0F'),
    colorMid: hex('#1F2430'),
    colorBright: hex('#4B5568'),
    colorCore: hex('#8E9BB0'),
    colorSpec: hex('#F8FAFC'),
    colorGrain: hex('#CBD5E1'),
    colorFresnel: hex('#E2E8F0'),
    viscosity: 0.24,
    specPower: 120.0,
    grainBase: 0.36,
  },
  neon_cyan: {
    colorDeep: hex('#002233'),
    colorMid: hex('#006B8F'),
    colorBright: hex('#00B4D8'),
    colorCore: hex('#48CAE4'),
    colorSpec: hex('#E0FBFC'),
    colorGrain: hex('#90E0EF'),
    colorFresnel: hex('#CAF0F8'),
    viscosity: 0.14,
    specPower: 88.0,
    grainBase: 0.48,
  },
};

export const LIQUID_THEME_META: readonly LiquidThemeMeta[] = [
  {
    id: 'crimson_liquid',
    name: 'Crimson Liquid',
    tagline: 'Flagship dark ruby meniscus & flowing silk depth',
    swatches: ['#38000A', '#9E001C', '#D90429', '#FF1E42'],
    specHex: '#FFE5EC',
  },
  {
    id: 'obsidian_mercury',
    name: 'Obsidian Mercury',
    tagline: 'Dense liquid graphite with mirror silver highlights',
    swatches: ['#090B0F', '#1F2430', '#4B5568', '#8E9BB0'],
    specHex: '#F8FAFC',
  },
  {
    id: 'neon_cyan',
    name: 'Neon Cyan',
    tagline: 'Low-viscosity bioluminescent azure plasma',
    swatches: ['#002233', '#006B8F', '#00B4D8', '#48CAE4'],
    specHex: '#E0FBFC',
  },
];

export function cloneThemeUniforms(src: LiquidThemeUniforms): LiquidThemeUniforms {
  return {
    colorDeep: [src.colorDeep[0], src.colorDeep[1], src.colorDeep[2]],
    colorMid: [src.colorMid[0], src.colorMid[1], src.colorMid[2]],
    colorBright: [src.colorBright[0], src.colorBright[1], src.colorBright[2]],
    colorCore: [src.colorCore[0], src.colorCore[1], src.colorCore[2]],
    colorSpec: [src.colorSpec[0], src.colorSpec[1], src.colorSpec[2]],
    colorGrain: [src.colorGrain[0], src.colorGrain[1], src.colorGrain[2]],
    colorFresnel: [src.colorFresnel[0], src.colorFresnel[1], src.colorFresnel[2]],
    viscosity: src.viscosity,
    specPower: src.specPower,
    grainBase: src.grainBase,
  };
}

function lerpRgbInto(out: RGB3, a: RGB3, b: RGB3, t: number): void {
  out[0] = a[0] + (b[0] - a[0]) * t;
  out[1] = a[1] + (b[1] - a[1]) * t;
  out[2] = a[2] + (b[2] - a[2]) * t;
}

/**
 * Zero-allocation uniform crossfade interpolation (`t` in `[0, 1]`).
 */
export function lerpThemeInto(
  out: LiquidThemeUniforms,
  from: LiquidThemeUniforms,
  to: LiquidThemeUniforms,
  t: number,
): void {
  const s = t <= 0 ? 0 : t >= 1 ? 1 : t * t * (3 - 2 * t);
  lerpRgbInto(out.colorDeep, from.colorDeep, to.colorDeep, s);
  lerpRgbInto(out.colorMid, from.colorMid, to.colorMid, s);
  lerpRgbInto(out.colorBright, from.colorBright, to.colorBright, s);
  lerpRgbInto(out.colorCore, from.colorCore, to.colorCore, s);
  lerpRgbInto(out.colorSpec, from.colorSpec, to.colorSpec, s);
  lerpRgbInto(out.colorGrain, from.colorGrain, to.colorGrain, s);
  lerpRgbInto(out.colorFresnel, from.colorFresnel, to.colorFresnel, s);
  out.viscosity = from.viscosity + (to.viscosity - from.viscosity) * s;
  out.specPower = from.specPower + (to.specPower - from.specPower) * s;
  out.grainBase = from.grainBase + (to.grainBase - from.grainBase) * s;
}
