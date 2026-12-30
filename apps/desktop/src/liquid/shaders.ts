/**
 * GLSL ES 3.00 shaders for the 2-pass WebGL2 Fluid-Metaball Liquid Ring Engine.
 *
 * Pass 1 (Half-Res FBO): Instanced Wyvill C² cubic-quartic metaball splats with
 * strictly non-negative additive packing compatible with both RGBA16F and RGBA8.
 *
 * Pass 2 (Full-Res Screen Triangle):
 * 1. Field-hugging 4-tap dilated ruby aura + subtle inner aperture refraction lens
 * 2. Resolution-independent central-diff / 8-tap Sobel 3D dome normals & asymptotic optical depth
 * 3. Deep blood-ruby Beer-Lambert volumetric absorption + dark rim AO + subsurface glow
 * 4. Refracted, velocity-advected internal molten-silk caustics (zero visual noise)
 * 5. Twin counter-weaving translucent liquid silk ribbons (true over/under depth weave)
 * 6. Curved studio-softbox reflection via reflect(-V, N) + double-rim Fresnel + travelling glint
 * 7. Smooth highlight-shoulder tone-mapping & exact premultiplied alpha composite
 */

export const PASS1_VERTEX_SHADER = `#version 300 es
precision highp float;

layout(location = 0) in vec2 aCorner;        // [-1, 1] quad corners
layout(location = 1) in vec4 aPosRadWeight;  // xy: sim pos, z: radius, w: kernel weight
layout(location = 2) in vec3 aVelExc;        // xy: velocity, z: excitation [0, 1]

uniform vec2 uAspectScale; // (min(1, H/W), min(1, W/H)) keeps circle perfectly round

out vec2 vUv;
out vec2 vVel;
out float vExc;
out float vWeight;

void main() {
  vUv = aCorner;
  vVel = aVelExc.xy;
  vExc = aVelExc.z;
  vWeight = aPosRadWeight.w;

  vec2 simPos = aPosRadWeight.xy + aCorner * aPosRadWeight.z;
  gl_Position = vec4(simPos * uAspectScale, 0.0, 1.0);
}
`;

export const PASS1_FRAGMENT_SHADER = `#version 300 es
precision highp float;

in vec2 vUv;
in vec2 vVel;
in float vExc;
in float vWeight;

uniform float uFieldScale; // 1.0 for RGBA16F, 0.12 for RGBA8 fallback

out vec4 fragColor;

void main() {
  float q = dot(vUv, vUv);
  if (q >= 1.0) discard;

  // Wyvill C2 compact cubic-quartic kernel (zero seam artifacts in grad(phi))
  float omq = 1.0 - q;
  float w = (omq * omq * omq) * vWeight;

  // Strictly non-negative velocity-bias packing for identical RGBA16F & RGBA8 recovery
  vec2 vNorm = clamp(vVel / 1.8, -1.0, 1.0);
  vec2 vPacked = 0.5 + 0.5 * vNorm;
  float exc = clamp(vExc, 0.0, 1.0);

  fragColor = vec4(w, w * vPacked.x, w * vPacked.y, w * exc) * uFieldScale;
}
`;

export const PASS2_VERTEX_SHADER = `#version 300 es
precision highp float;

out vec2 vUv;

void main() {
  // Single full-screen triangle via gl_VertexID (0, 1, 2)
  float x = float((gl_VertexID & 1) << 2) - 1.0;
  float y = float((gl_VertexID & 2) << 1) - 1.0;
  vUv = vec2(x, y) * 0.5 + 0.5;
  gl_Position = vec4(x, y, 0.0, 1.0);
}
`;

export const PASS2_FRAGMENT_SHADER = `#version 300 es
precision highp float;

in vec2 vUv;

uniform sampler2D uFieldTex;
uniform vec2 uTexelSize;
uniform float uFieldScale;
uniform float uUseSobel;
uniform float uIsoThreshold;
uniform float uOpacity;
uniform vec4 uAudioBands;  // x: low, y: mid, z: high, w: processingMix
uniform float uAudioEnergy;
uniform vec4 uOrbit;       // x: scaleCurrent, y: rotation, z: flowTime, w: effectiveRadius
uniform float uVeilMix;
uniform float uErrorFlash;

// Parameterized theme uniforms (300ms crossfade, zero shader recompilation)
uniform vec3 uColorDeep;
uniform vec3 uColorMid;
uniform vec3 uColorBright;
uniform vec3 uColorCore;
uniform vec3 uColorSpec;
uniform vec3 uColorGrain;
uniform vec3 uColorFresnel;
uniform float uSpecPower;
uniform float uGrainBase;

out vec4 fragColor;

float samplePhi(vec2 uv) {
  return textureLod(uFieldTex, uv, 0.0).r / max(uFieldScale, 1e-4);
}

// Resolution-independent spatial gradient d(phi)/d(uv) — identical across
// 102px..320px FBO sizes and across RGBA16F central-diff vs RGBA8 8-tap Sobel.
vec2 computeGradientUv(vec2 uv) {
  if (uUseSobel > 0.5) {
    vec2 t = uTexelSize * 1.05;
    float tl = samplePhi(uv + vec2(-t.x,  t.y));
    float tc = samplePhi(uv + vec2( 0.0,  t.y));
    float tr = samplePhi(uv + vec2( t.x,  t.y));
    float ml = samplePhi(uv + vec2(-t.x,  0.0));
    float mr = samplePhi(uv + vec2( t.x,  0.0));
    float bl = samplePhi(uv + vec2(-t.x, -t.y));
    float bc = samplePhi(uv + vec2( 0.0, -t.y));
    float br = samplePhi(uv + vec2( t.x, -t.y));
    float gx = (tr + 2.0 * mr + br) - (tl + 2.0 * ml + bl);
    float gy = (tl + 2.0 * tc + tr) - (bl + 2.0 * bc + br);
    return vec2(gx, gy) / max(8.0 * t, vec2(1e-5));
  } else {
    vec2 t = uTexelSize;
    float r = samplePhi(uv + vec2( t.x,  0.0));
    float l = samplePhi(uv + vec2(-t.x,  0.0));
    float u = samplePhi(uv + vec2( 0.0,  t.y));
    float d = samplePhi(uv + vec2( 0.0, -t.y));
    return vec2(r - l, u - d) / max(2.0 * t, vec2(1e-5));
  }
}

void main() {
  vec4 raw = texture(uFieldTex, vUv);
  float invScale = 1.0 / max(uFieldScale, 1e-4);
  float phi = raw.r * invScale;

  // Compute screen-space derivatives BEFORE any conditional discard (uniform 2x2 quads).
  float fw = clamp(fwidth(phi), 0.004, 0.065);
  float edgeAlpha = smoothstep(uIsoThreshold - fw, uIsoThreshold + fw, phi);

  vec2 uvC = vUv * 2.0 - 1.0;
  float canvasR = length(uvC);
  // Strict border vignette (monotone smoothstep edge0 < edge1 per GLSL ES 3.00 §8.3)
  // guarantees alpha == 0.0 before canvas edges with zero UB across ANGLE/Vulkan/Metal.
  float edgeSafe = 1.0 - smoothstep(0.77, 0.975, canvasR);
  edgeAlpha *= 1.0 - smoothstep(0.962, 0.996, canvasR);

  vec2 p = uvC / max(uOrbit.x, 0.15);
  float r = length(p);
  float rRing = uOrbit.w;

  // Screen-space AA width for analytic silk ribbons (computed before any discard for uniform 2x2 quads)
  float pxW = max(fwidth(r), 0.0055);

  bool nearRing = abs(r - rRing) < 0.34;
  // Immediate early-out for empty center aperture and outer background pixels
  if (edgeAlpha < 0.001 && !nearRing && phi < 0.006) discard;
  if (edgeAlpha < 0.001 && edgeSafe < 0.001) discard;

  float angle = r > 1e-5 ? atan(p.y, p.x) : 0.0;
  float phase = angle + uOrbit.y;
  float ft = uOrbit.z;
  float low = uAudioBands.x;
  float mid = uAudioBands.y;
  float high = uAudioBands.z;
  float proc = uAudioBands.w;

  // Twin counter-weaving translucent liquid silk ribbons locked to the ring's exact world-frame
  // breathing radius & mode-2/3 deformations (computed only near the ring when veil is visible).
  float veilFade = smoothstep(0.58, 0.96, uOrbit.x) * edgeSafe * uVeilMix;
  float alphaA = 0.0;
  float coreA = 0.0;
  float skirtA = 0.0;
  float frontA = 0.0;
  float ribbonOutA = 0.0;
  vec3 ribbonColA = vec3(0.0);

  float alphaB = 0.0;
  float coreB = 0.0;
  float skirtB = 0.0;
  float frontB = 0.0;
  float ribbonOutB = 0.0;
  vec3 ribbonColB = vec3(0.0);

  if (veilFade > 0.001 && nearRing) {
    float baseFollow =
      (0.022 + low * 0.052) * sin(2.0 * angle + 1.65 * ft + 0.40 * sin(ft * 0.63)) +
      (0.015 + mid * 0.046 + 0.022 * proc) * sin(3.0 * angle - 2.35 * ft + 0.38 * cos(ft * 0.87));

    // Primary translucent ruby-silk ribbon (intimately woven along the liquid surface tension)
    float ampA = 0.036 + 0.044 * uAudioEnergy + 0.022 * mid + 0.018 * proc;
    float wavePhaseA = 2.0 * phase - 1.75 * ft + 0.42 * sin(ft * 0.53);
    float rSilkA = rRing + baseFollow * 0.72 + ampA * sin(wavePhaseA)
                 + (0.010 + 0.015 * high) * sin(4.0 * phase + 2.9 * ft);
    float zSilkA = cos(wavePhaseA); // > 0 passes in front of core, < 0 passes behind
    float widthA = (0.015 + 0.011 * uAudioEnergy + 0.006 * proc) * (0.66 + 0.34 * abs(sin(wavePhaseA)));
    float distA = abs(r - rSilkA);
    alphaA = (1.0 - smoothstep(widthA * 0.85 - pxW, widthA * 1.15 + pxW * 1.6, distA)) * veilFade;
    coreA = exp(-distA * distA / max(widthA * widthA * 0.36, 1e-5)) * veilFade;
    skirtA = exp(-distA * distA / max(widthA * widthA * 2.4, 1e-5)) * veilFade;

    // Secondary delicate crimson-glass counter-ribbon (soft liquid veil, never wire-thin)
    float ampB = 0.027 + 0.034 * uAudioEnergy + 0.020 * high + 0.024 * proc;
    float wavePhaseB = 3.0 * phase + 2.15 * ft - 0.35 * cos(ft * 0.71);
    float rSilkB = rRing + baseFollow * 0.58 + ampB * sin(wavePhaseB);
    float zSilkB = cos(wavePhaseB);
    float widthB = (0.012 + 0.0085 * uAudioEnergy + 0.0065 * proc) * (0.64 + 0.36 * abs(sin(wavePhaseB)));
    float distB = abs(r - rSilkB);
    alphaB = (1.0 - smoothstep(widthB * 0.85 - pxW, widthB * 1.15 + pxW * 1.6, distB)) * veilFade;
    coreB = exp(-distB * distB / max(widthB * widthB * 0.34, 1e-5)) * veilFade;
    skirtB = exp(-distB * distB / max(widthB * widthB * 2.3, 1e-5)) * veilFade;

    frontA = smoothstep(-0.22, 0.30, zSilkA);
    frontB = smoothstep(-0.22, 0.30, zSilkB);

    // Taper brightness along ribbons so crests gleam like liquid glass while staying deep blood-ruby
    float gleamA = 0.36 + 0.64 * pow(max(0.0, 0.5 + 0.5 * cos(phase - 0.35 + ft * 0.8)), 3.0) + 0.32 * proc;
    float gleamB = 0.34 + 0.66 * pow(max(0.0, 0.5 + 0.5 * cos(phase + 2.25 - ft * 1.1)), 3.5)
                 + 0.62 * proc * pow(max(0.0, 0.5 + 0.5 * cos(angle + ft * 2.65)), 4.0);

    ribbonColA = mix(uColorDeep, uColorMid, 0.48 + 0.32 * skirtA);
    ribbonColA = mix(ribbonColA, uColorBright, 0.45 + 0.35 * alphaA);
    ribbonColA = mix(ribbonColA, uColorCore, coreA * 0.62);
    ribbonColA += uColorSpec * (coreA * (0.18 + 0.44 * gleamA * gleamA + 0.22 * high));
    ribbonColA = clamp(ribbonColA / (1.0 + 0.30 * max(ribbonColA, vec3(0.0))), 0.0, 1.0);

    ribbonColB = mix(uColorMid, uColorBright, 0.52 + 0.28 * alphaB);
    ribbonColB = mix(ribbonColB, uColorCore, coreB * 0.58);
    ribbonColB += uColorSpec * (coreB * (0.20 + 0.48 * gleamB * gleamB));
    ribbonColB = clamp(ribbonColB / (1.0 + 0.30 * max(ribbonColB, vec3(0.0))), 0.0, 1.0);

    // Ribbon contribution outside or behind the solid core (strictly valid premultiplied alpha)
    ribbonOutA = clamp(
      (alphaA * 0.42 + skirtA * 0.16 + coreA * 0.28) * (0.48 + 0.34 * uAudioEnergy + 0.22 * proc),
      0.0,
      1.0
    );
    ribbonOutB = clamp(
      (alphaB * 0.34 + skirtB * 0.13 + coreB * 0.26) * (0.38 + 0.36 * uAudioEnergy + 0.34 * proc),
      0.0,
      1.0
    );
  }

  // Layer 1: Field-hugging dilated ruby aura + behind-core silk ribbons
  vec4 under = vec4(0.0);
  if (edgeAlpha < 0.999) {
    if (phi > 0.005 || nearRing) {
      vec2 off = vec2(0.025);
      float phiDilated = 0.25 * (
        samplePhi(vUv + vec2( off.x,  off.y)) +
        samplePhi(vUv + vec2(-off.x,  off.y)) +
        samplePhi(vUv + vec2( off.x, -off.y)) +
        samplePhi(vUv + vec2(-off.x, -off.y))
      );
      float tightGlow = pow(smoothstep(0.015, uIsoThreshold, phi), 2.3);
      float wideGlow = pow(smoothstep(0.025, uIsoThreshold * 1.18, phiDilated), 1.95);
      float innerClear = mix(0.36, 1.0, smoothstep(0.26, 0.52, r));
      float aura = clamp(
        (tightGlow * 0.23 + wideGlow * 0.12)
          * (0.74 + 0.46 * uAudioEnergy + 0.22 * low)
          * innerClear * edgeSafe,
        0.0,
        1.0
      );
      vec3 auraCol = clamp(mix(uColorMid, uColorBright, 0.58 + 0.30 * uAudioEnergy), 0.0, 1.0);
      under = vec4(auraCol * aura, aura);
    }

    // Composite aura + visible silk ribbons in premultiplied alpha space
    if (ribbonOutA > 0.0005) {
      vec4 rA = vec4(ribbonColA * ribbonOutA, ribbonOutA);
      under = rA + under * (1.0 - rA.a);
    }
    if (ribbonOutB > 0.0005) {
      vec4 rB = vec4(ribbonColB * ribbonOutB, ribbonOutB);
      under = rB + under * (1.0 - rB.a);
    }

    if (edgeAlpha < 0.001) {
      if (under.a < 0.0015) discard;
      fragColor = under * uOpacity;
      return;
    }
  }

  // Unpack velocity & spatially localized excitation safely from non-negative sums
  float safeW = max(raw.r, 1e-4);
  vec2 vel = ((raw.gb / safeW) * 2.0 - 1.0) * 1.8;
  float exc = clamp(raw.a / safeW, 0.0, 1.0);

  // Layer 2: Non-saturating asymptotic optical depth & resolution-independent 3D dome normal
  float phiExcess = max(phi - uIsoThreshold, 0.0);
  float thickness = 1.0 - exp(-phiExcess * 0.66);
  float sqrtT = sqrt(thickness);

  vec2 grad = computeGradientUv(vUv) * 0.010;
  float domeSlope = mix(2.65, 0.70, sqrtT);
  float domeZ = mix(0.18, 1.14, sqrtT);
  vec3 N = normalize(vec3(-grad * domeSlope, domeZ));
  vec3 V = vec3(0.0, 0.0, 1.0);
  vec3 R = reflect(-V, N);
  float NdotV = clamp(dot(N, V), 0.0, 1.0);

  // Calmly drifting studio key & lower-right ruby bounce rig
  float lightDrift = 0.14 * sin(ft * 0.45);
  vec3 L1 = normalize(vec3(-0.44 + lightDrift, 0.66, 0.80));
  vec3 L2 = normalize(vec3(0.54 - lightDrift * 0.6, -0.62, 0.48));
  vec3 H1 = normalize(L1 + V);
  vec3 H2 = normalize(L2 + V);

  float wrapDiff = clamp((dot(N, L1) + 0.36) / 1.36, 0.0, 1.0);
  float NdotL2 = max(dot(N, L2), 0.0);

  // Layer 3: Deep blood-ruby Beer-Lambert absorption + obsidian-maroon rim AO
  // Deep shadow contrast makes the molten crimson veins and liquid glass speculars pop!
  float rimAo = smoothstep(0.0, 0.25, thickness);
  float beerCore = 1.0 - exp(-thickness * 2.15);
  vec3 bodyColor = mix(uColorDeep * 0.68, uColorDeep, smoothstep(0.0, 0.14, thickness));
  bodyColor = mix(bodyColor, uColorMid, smoothstep(0.08, 0.38, thickness));
  bodyColor = mix(bodyColor, uColorBright, smoothstep(0.28, 0.78, beerCore));
  float heartGlow = smoothstep(0.40, 0.95, thickness) * (0.34 + 0.66 * wrapDiff);
  bodyColor = mix(
    bodyColor,
    uColorCore,
    heartGlow * (0.28 + 0.38 * exc + 0.20 * low + 0.14 * uAudioEnergy)
  );
  bodyColor *= mix(0.42, 1.06, rimAo) * (0.30 + 0.76 * wrapDiff);
  bodyColor += uColorBright * (NdotL2 * 0.22 * rimAo);

  // Local radial & clockwise-tangent basis
  vec2 radialDir = p / max(r, 0.001);
  vec2 cwTanDir = vec2(radialDir.y, -radialDir.x);

  // Layer 4: High-contrast refracted internal braided molten-ruby silk caustics (zero noise)
  float silkMask = smoothstep(0.07, 0.30, thickness) * (1.0 - smoothstep(0.42, 1.0, thickness * 0.58));
  vec2 refrP = p - N.xy * (0.062 + 0.028 * thickness);
  float flowAlong = (dot(refrP, refrP) > 1e-8 ? atan(refrP.y, refrP.x) : angle) + uOrbit.y;
  float vTanField = dot(vel, cwTanDir);
  float advect = clamp(vTanField, -2.0, 2.0) * 0.30;

  float braidA = sin(
    2.0 * flowAlong - ft * 1.20 + thickness * 5.8 + advect +
    0.52 * sin(3.0 * flowAlong + ft * 0.76)
  );
  float braidB = sin(
    3.0 * flowAlong + ft * 0.92 - thickness * 6.8 - advect * 0.72 +
    0.46 * cos(2.0 * flowAlong - ft * 0.64)
  );
  float strandA = pow(max(0.0, 0.5 + 0.5 * braidA), 5.5);
  float strandB = pow(max(0.0, 0.5 + 0.5 * braidB), 6.5);
  float silkInter = strandA * strandB;

  // Velvet dark-ruby wave troughs alternating with luminous molten pools
  float pool = 0.5 + 0.5 * sin(2.0 * phase - ft * 0.58 + 0.58 * sin(3.0 * angle + ft * 0.78));
  vec3 rgb = bodyColor * (0.48 + 0.54 * pool);

  float silkGain = (0.48 + 0.52 * uGrainBase) *
    (0.62 + 0.62 * exc + 0.46 * mid + 0.30 * proc);
  vec3 silkColA = mix(uColorBright, uColorCore, 0.65);
  vec3 silkColB = mix(uColorCore, uColorGrain, 0.55);
  rgb += silkColA * (strandA * silkGain * silkMask * (0.45 + 0.65 * wrapDiff));
  rgb += silkColB * (strandB * silkGain * 0.78 * silkMask * (0.42 + 0.68 * wrapDiff));
  // Crystalline focal gleam where the two internal molten strands cross
  rgb += uColorSpec * (silkInter * silkMask * (0.36 + 0.48 * exc + 0.30 * high));

  // Layer 5: Inner & outer meniscus double-rim refraction + Schlick Fresnel dispersion
  float facing = dot(N.xy, radialDir);
  float outerMask = smoothstep(-0.18, 0.18, facing);
  float fresnel = 0.055 + (1.0 - 0.055) * pow(max(1.0 - NdotV, 0.0), 4.4);

  float keyOrbit = pow(max(0.0, cos(phase - 0.24)), 4.5);
  float oppositeKey = pow(max(0.0, cos(phase + 2.86 + 0.22 * sin(ft * 0.6))), 6.0);
  float procComet = proc * pow(max(0.0, 0.5 + 0.5 * cos(angle + ft * 2.65)), 6.0);

  // Crisp outer wet clearcoat rim with subtle theme-faithful Fresnel dispersion
  float outerLip = exp(-80.0 * (thickness - 0.125) * (thickness - 0.125)) * outerMask;
  vec3 dispFresnel = mix(
    uColorFresnel,
    uColorSpec,
    clamp(0.32 + 0.48 * fresnel + 0.24 * high, 0.0, 1.0)
  );
  rgb += dispFresnel * outerLip * (0.22 + 0.62 * keyOrbit + 0.24 * pool);

  // Inner aperture refracted ruby lens glow (light concentrated along inner meniscus)
  float innerLip = exp(-50.0 * (thickness - 0.20) * (thickness - 0.20)) * (1.0 - outerMask);
  float innerCaustic = exp(-38.0 * (facing + 0.52) * (facing + 0.52));
  rgb += uColorCore * innerLip * (0.30 + 0.78 * oppositeKey + 0.42 * exc);
  rgb += mix(uColorBright, uColorCore, 0.68) * innerCaustic * (0.22 + 0.62 * pool + 0.38 * procComet);

  // Layer 6: Curved studio-softbox reflection (reflect(-V, N)) + dual clearcoat + travelling glint
  float envRot = uOrbit.y * 0.35;
  float ce = cos(envRot);
  float se = sin(envRot);
  vec2 rRot = vec2(ce * R.x - se * R.y, se * R.x + ce * R.y);

  float sb1Dist = abs(dot(rRot, normalize(vec2(-0.52, 0.85))) - 0.56);
  float sb1Span = smoothstep(-0.30, 0.36, dot(rRot, normalize(vec2(0.85, 0.52))) + 0.50);
  float softbox1 = exp(-40.0 * sb1Dist * sb1Dist) * sb1Span * smoothstep(-0.14, 0.44, R.z);

  float sb2Dist = abs(dot(rRot, normalize(vec2(0.62, -0.78))) - 0.62);
  float softbox2 = exp(-28.0 * sb2Dist * sb2Dist) * smoothstep(-0.22, 0.35, R.z) * 0.44;

  // Razor-crisp curved shoulder highlight & travelling diamond-ruby pinpoint glint
  float shoulderStrip = exp(-86.0 * (facing - 0.33) * (facing - 0.33));
  float travelArc = pow(max(0.0, cos(phase - 0.22)), 5.5);
  float travelPin = pow(max(0.0, cos(phase - 0.15)), 46.0);
  float counterPin = pow(max(0.0, cos(phase + 2.95)), 52.0);

  float spec1 = pow(max(dot(N, H1), 0.0), uSpecPower);
  float sheen1 = pow(max(dot(N, H1), 0.0), 22.0) * 0.14;
  float spec2 = pow(max(dot(N, H2), 0.0), uSpecPower * 0.45) * 0.28;

  rgb += uColorSpec * (softbox1 * (0.76 + 0.26 * high) + spec1 * 0.94 + sheen1);
  rgb += uColorSpec * shoulderStrip * (
    0.72 * travelArc +
    0.68 * travelPin * (1.0 + 0.60 * high) +
    0.42 * oppositeKey +
    0.44 * counterPin
  );
  rgb += dispFresnel * (softbox2 * 0.55 + spec2 + fresnel * (0.34 + 0.22 * uAudioEnergy) * rimAo);

  // Over/under optical integration of the twin translucent silk ribbons across the glossy core:
  // Front-passing segments glide over the dark ruby surface as glowing translucent glass veins;
  // Back-passing segments softly illuminate the translucent core from behind.
  float overA = (alphaA * 0.72 + skirtA * 0.28) * mix(0.14, 0.48, frontA) * (0.44 + 0.36 * uAudioEnergy + 0.24 * proc);
  float overB = (alphaB * 0.70 + skirtB * 0.26) * mix(0.12, 0.44, frontB) * (0.36 + 0.38 * uAudioEnergy + 0.34 * proc);
  rgb += ribbonColA * overA * (0.48 + 0.52 * coreA);
  rgb += ribbonColB * overB * (0.46 + 0.54 * coreB);

  // Luminous gliding pearl comet highlight during Processing state
  rgb += mix(uColorCore, uColorSpec, 0.54) * procComet * (0.50 * rimAo + 0.46 * shoulderStrip);

  // Error warning flash pulse (smooth crimson intensity spike before dismissing)
  if (uErrorFlash > 0.001) {
    rgb = mix(rgb, vec3(1.0, 0.12, 0.24), uErrorFlash * 0.55);
  }

  // Smooth highlight shoulder tone-mapping clamped strictly to [0, 1] so premultiplied
  // alpha (rgb * outA <= outA) is invariant across all desktop compositors and white UIs.
  vec3 posRgb = max(rgb, vec3(0.0));
  rgb = clamp(posRgb / (1.0 + 0.32 * posRgb), 0.0, 1.0);

  // Exact premultiplied alpha composite against transparent desktop background
  float outA = clamp(edgeAlpha * uOpacity, 0.0, 1.0);
  fragColor = vec4(rgb * outA, outA) + under * ((1.0 - edgeAlpha) * uOpacity);
}
`;
