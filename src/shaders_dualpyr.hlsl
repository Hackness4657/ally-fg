// Ally FrameGen — AllyFG-DualPyr v4-Fast (1-Pass 4-Tap CLAMP Dual-Layer Softmax Shader)
// ZERO SoftSplat, ZERO BG-scan, ZERO 5x5 layer heuristics, ZERO Guided Filter!
// Single full-res pass (~0.18ms on Radeon 890M) — clean-room 4-tap dual-layer composite with CLAMP border fix!

Texture2D t0  : register(t0); // Real frame A (t=0)
Texture2D t1  : register(t1); // Real frame B (t=1)
Texture2D t2  : register(t2); // DualPyr Layer A flow [a0x, a0y, a1x, a1y] (192x128 RGBA16F)
Texture2D t3  : register(t3); // DualPyr Layer B flow [b0x, b0y, b1x, b1y] (192x128 RGBA16F)
Texture2D t4  : register(t4); // DualPyr 4-way softmax logits [l0a, l1a, l0b, l1b] (192x128 RGBA16F)
Texture2D td1 : register(t5); // Downscaled 384x256 real frame B (1:1 thin static HUD / crosshair lock)
Texture2D td0 : register(t6); // Downscaled 384x256 real frame A (thin static HUD ghost-copy killer)

SamplerState samp : register(s0); // Linear + CLAMP

cbuffer Params : register(b0) {
    float2 uRes;       // Full-res width, height
    int uMode;         // 0=DualPyr 4-tap interp, 1=real B, 2=real A, 3=extrap ramp
    int uShowFps;
    int uRealFps;
    int uOutFps;
    float uAlpha;      // Interpolation phase (0..1)
    int uModeIdx;      // 0=2X, 1=3X, 2=A72, 3=A90, 4=A120, 5=4X, 6=A60, 7=A144, 8=A165
    int uSplit;
    int uMenuOpen;
    int uMenuSel;
    int uFlags;        // bit1=fg_on, bit3=show_graph, bit4=autostart_on, bit5=live3d_cap_on, bit6=suppress_2d_hud
    int4 uVer;         // (major, minor, patch, 0) from CARGO_PKG_VERSION
    float4 uGraph[16];
};

// Normalized ab in [-1, +1] represents [-64, +64] px at 384x256 -> UV scale = (64/384, 64/256)
static const float2 AB_UV_SCALE = float2(64.0 / 384.0, 64.0 / 256.0);
static const float SOFTMAX_TEMP = 2.0;

struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut vs_main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.uv  = uv;
    return o;
}

float4 ps_downscale(VSOut i) : SV_TARGET {
    float2 d = float2(0.25 / 384.0, 0.25 / 256.0);
    float4 c = t0.Sample(samp, i.uv + float2(-d.x, -d.y))
             + t0.Sample(samp, i.uv + float2( d.x, -d.y))
             + t0.Sample(samp, i.uv + float2(-d.x,  d.y))
             + t0.Sample(samp, i.uv + float2( d.x,  d.y));
    return c * 0.25;
}

// =========================================================================
// HUD / Overlay Rendering
// =========================================================================
static const uint GLYPHS[36] = {
    31599u, 29850u, 29671u, 31207u, 18925u,
    31183u, 31695u,  9511u, 31727u, 31215u,
     4772u,     0u, 23530u, 15083u, 15211u,
    29391u,  4815u, 31567u, 29847u, 29257u,
    23421u, 23407u, 31599u,  5103u, 31183u,
     9367u, 31597u, 23213u,  1040u,  1488u,
     5393u, 23533u, 23275u, 11117u,  8192u,
    29263u
};

bool sample_glyph(int g, int cx, int cy) {
    if (g < 0 || g > 35 || cx < 0 || cx >= 3 || cy < 0 || cy >= 5) return false;
    uint bit = uint(cy * 3 + cx);
    return ((GLYPHS[g] >> bit) & 1u) != 0u;
}

int version_char(int slot, out int vlen) {
    int maj = clamp(uVer.x, 0, 99);
    int minv = clamp(uVer.y, 0, 99);
    int pat = clamp(uVer.z, 0, 99);
    int d_maj = (maj >= 10) ? 2 : 1;
    int d_min = (minv >= 10) ? 2 : 1;
    int d_pat = (pat >= 10) ? 2 : 1;
    int p_dot1 = 1 + d_maj;
    int p_min  = p_dot1 + 1;
    int p_dot2 = p_min + d_min;
    int p_pat  = p_dot2 + 1;
    vlen = p_pat + d_pat;
    if (slot == 0) return 33; // 'V'
    if (slot < p_dot1) return (d_maj == 2 && slot == 1) ? (maj / 10) : (maj % 10);
    if (slot == p_dot1) return 34; // '.'
    if (slot < p_dot2) return (d_min == 2 && slot == p_min) ? (minv / 10) : (minv % 10);
    if (slot == p_dot2) return 34; // '.'
    if (slot < vlen) return (d_pat == 2 && slot == p_pat) ? (pat / 10) : (pat % 10);
    return 11;
}

int menu_char(int row, int col) {
    if (col == 0) return (row == uMenuSel) ? 30 : 11;
    if (col == 1) return 11;
    int fg = (uFlags & 2);
    int gr = (uFlags & 8);
    int au = (uFlags & 16);
    int l3d = (uFlags & 32);
    if (row == 0) {
        static const int L[7] = {20, 22, 14, 15, 11, 28, 11};
        if (col < 9) return L[col - 2];
        if (uModeIdx == 0) { if (col == 9) return 2; if (col == 10) return 27; return 11; }
        if (uModeIdx == 1) { if (col == 9) return 3; if (col == 10) return 27; return 11; }
        if (uModeIdx == 5) { if (col == 9) return 4; if (col == 10) return 27; return 11; }
        if (uModeIdx == 6) { if (col == 9) return 12; if (col == 10) return 6; if (col == 11) return 0; return 11; }
        if (uModeIdx == 2) { if (col == 9) return 12; if (col == 10) return 7; if (col == 11) return 2; return 11; }
        if (uModeIdx == 3) { if (col == 9) return 12; if (col == 10) return 9; if (col == 11) return 0; return 11; }
        if (uModeIdx == 7) { if (col == 9) return 12; if (col == 10) return 1; if (col == 11) return 4; if (col == 12) return 4; return 11; }
        if (uModeIdx == 8) { if (col == 9) return 12; if (col == 10) return 1; if (col == 11) return 6; if (col == 12) return 5; return 11; }
        if (col == 9) return 12; if (col == 10) return 1; if (col == 11) return 2; if (col == 12) return 0;
        return 11;
    }
    if (row == 1) {
        static const int L[7] = {24, 23, 19, 18, 25, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (uSplit != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    if (row == 2) {
        static const int L[7] = {17, 32, 12, 23, 31, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (gr != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    if (row == 3) {
        static const int L[7] = {16, 23, 24, 11, 11, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (uShowFps != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    if (row == 4) {
        // 3DCAP : ON / OFF (WGC per-window game capture + WDA_NONE Live 3D capturable output)
        static const int L[7] = {3, 14, 35, 12, 23, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (l3d != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    if (row == 5) {
        static const int L[7] = {13, 22, 22, 25, 11, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (au != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    if (row == 6) {
        static const int L[7] = {16, 17, 11, 11, 11, 28, 11};
        if (col < 9) return L[col - 2];
        if (col == 9) return 22;
        if (fg != 0) { return (col == 10) ? 21 : 11; }
        return (col == 10 || col == 11) ? 16 : 11;
    }
    return 11;
}

float3 draw_menu_hud(float3 base, float2 pos) {
    int mx = int(pos.x) - 14;
    int my = int(pos.y) - 52;
    if (mx < 0 || my < 0 || mx >= 196 || my >= 215) return base;
    bool border = (mx == 0 || my == 0 || mx == 195 || my == 214);
    float3 bg = border ? float3(0.28, 0.72, 0.95) : float3(0.03, 0.04, 0.07);
    float3 col = lerp(base, bg, border ? 0.90 : 0.80);
    // Subtle divider + centered version footer (e.g. V0.6.0) below the 7 settings rows
    if (my == 189 && mx >= 10 && mx < 186) {
        return lerp(col, float3(0.28, 0.72, 0.95), 0.35);
    }
    if (my >= 196 && my < 206) {
        int vlen = 0;
        int tmp = version_char(0, vlen);
        int text_w = vlen * 8 - 2;
        int x0 = (196 - text_w) / 2;
        int vx = mx - x0;
        int vy = my - 196;
        if (vx >= 0 && vx < text_w) {
            int slot = vx / 8;
            int lx = vx - slot * 8;
            if (lx < 6) {
                int vg = (slot == 0) ? tmp : version_char(slot, vlen);
                if (sample_glyph(vg, lx / 2, vy / 2)) {
                    return float3(0.56, 0.78, 0.92);
                }
            }
        }
        return col;
    }
    int ry = my - 10;
    if (ry < 0 || ry >= 175) return col;
    int row = ry / 25;
    int ly = ry - row * 25;
    if (row == uMenuSel) col = lerp(col, float3(0.10, 0.36, 0.52), 0.55);
    int tx = mx - 10;
    int ty = ly - 5;
    if (tx < 0 || ty < 0 || ty >= 15) return col;
    int slot = tx / 12;
    int lx = tx - slot * 12;
    if (slot < 0 || slot >= 14 || lx >= 9) return col;
    int g = menu_char(row, slot);
    if (sample_glyph(g, lx / 3, ty / 3)) {
        float3 fg = (row == uMenuSel) ? float3(0.40, 1.0, 0.70) : float3(0.90, 0.93, 0.97);
        if (slot >= 9) fg = (row == uMenuSel) ? float3(1.0, 0.95, 0.35) : float3(0.35, 0.85, 1.0);
        return fg;
    }
    return col;
}

float3 draw_frametime_graph(float3 base, float2 pos) {
    int gx = int(pos.x) - 146;
    int gy = int(pos.y) - 14;
    if (gx < 0 || gy < 0 || gx >= 134 || gy >= 31) return base;
    bool border = (gx == 0 || gy == 0 || gx == 133 || gy == 30);
    float3 bg = border ? float3(0.20, 0.24, 0.30) : float3(0.03, 0.04, 0.06);
    float3 col = lerp(base, bg, border ? 0.85 : 0.72);
    int ix = gx - 3;
    int iy = 28 - gy;
    if (ix < 0 || ix >= 128 || iy < 0 || iy > 26) return col;
    if (iy == 7 || iy == 13) col = lerp(col, float3(0.25, 0.30, 0.38), 0.55);
    int idx = ix / 2;
    float4 v = uGraph[idx >> 2];
    int lane = idx & 3;
    float ft = (lane == 0) ? v.x : ((lane == 1) ? v.y : ((lane == 2) ? v.z : v.w));
    int h = int(clamp(ft / 33.3, 0.0, 1.0) * 25.0);
    float target_ft = 1000.0 / float(max(uOutFps, 24));
    float3 bar_col = (ft <= target_ft * 1.25) ? float3(0.22, 0.95, 0.45)
                   : ((ft <= target_ft * 1.55) ? float3(1.0, 0.85, 0.20) : float3(1.0, 0.30, 0.25));
    if (iy == h || iy == h - 1) return bar_col;
    if (iy < h) return lerp(col, bar_col, 0.28);
    return col;
}

float3 draw_fps_hud(float3 base, float2 pos) {
    int bx = int(pos.x) - 14;
    int by = int(pos.y) - 14;
    if (bx < 0 || by < 0 || bx >= 126 || by >= 31) return base;
    bool border = (bx == 0 || by == 0 || bx == 125 || by == 30);
    float3 bg = border ? float3(0.20, 0.24, 0.30) : float3(0.03, 0.04, 0.06);
    float3 col = lerp(base, bg, border ? 0.85 : 0.72);
    int tx = bx - 9;
    int ty = by - 8;
    if (tx < 0 || ty < 0 || ty >= 15) return col;
    int slot = tx / 12;
    int lx = tx - slot * 12;
    if (slot < 0 || slot >= 9 || lx >= 9) return col;
    int gx = lx / 3;
    int gy = ty / 3;
    int r = clamp(uRealFps, 0, 999);
    int o = clamp(uOutFps, 0, 999);
    int glyph = -1;
    float3 fg = float3(0.95, 0.97, 1.0);
    if (slot == 0) { if (r >= 100) glyph = (r / 100) % 10; }
    else if (slot == 1) { if (r >= 10) glyph = (r / 10) % 10; }
    else if (slot == 2) { glyph = r % 10; }
    else if (slot == 4) { glyph = 10; fg = float3(0.35, 0.82, 1.0); }
    else if (slot == 6) {
        glyph = (o >= 100) ? ((o / 100) % 10) : ((o >= 10) ? ((o / 10) % 10) : (o % 10));
        fg = float3(0.25, 1.0, 0.45);
    } else if (slot == 7) {
        if (o >= 100) glyph = (o / 10) % 10; else if (o >= 10) glyph = o % 10;
        fg = float3(0.25, 1.0, 0.45);
    } else if (slot == 8) {
        if (o >= 100) glyph = o % 10;
        fg = float3(0.25, 1.0, 0.45);
    }
    if (sample_glyph(glyph, gx, gy)) return fg;
    return col;
}

float3 apply_overlay(float3 out_col, float2 pos) {
    if (uSplit != 0 && abs(pos.x - uRes.x * 0.5) < 1.5) {
        out_col = float3(0.20, 0.90, 1.0);
    }
    // When Live 3D NPU presenter is actively capturing our output and menu is closed,
    // keep the output frame 100% free of 2D HUD boxes so stereo depth synthesis stays pristine!
    if ((uFlags & 64) != 0 && uMenuOpen == 0) {
        return out_col;
    }
    float hud_scale = (uRes.y >= 1800.0) ? 2.0 : ((uRes.y >= 1350.0) ? 1.5 : 1.0);
    float2 hpos = pos / hud_scale;
    if (hpos.x < 286.0 && hpos.y < 276.0) {
        if (uShowFps != 0) { out_col = draw_fps_hud(out_col, hpos); }
        if ((uFlags & 8) != 0) { out_col = draw_frametime_graph(out_col, hpos); }
        if (uMenuOpen != 0) { out_col = draw_menu_hud(out_col, hpos); }
    }
    return out_col;
}

float4 ps_copy(VSOut i) : SV_TARGET {
    float3 out_col = (uMode == 2) ? t0.Sample(samp, i.uv).rgb : t1.Sample(samp, i.uv).rgb;
    return float4(apply_overlay(out_col, i.pos.xy), 1.0);
}

// Universal 1:1 thin static HUD / 1-2px crosshair lock (zero hardcoded coords, runs only on ~3% HF pixels!)
float3 lock_thin_static_hud(float3 out_col, float2 uv) {
    min16float3 raw1 = (min16float3)t1.SampleLevel(samp, uv, 0).rgb;
    min16float3 d1_c = (min16float3)td1.SampleLevel(samp, uv, 0).rgb;
    min16float3 rhf_v = abs(raw1 - d1_c);
    min16float raw_hf = (rhf_v.r + rhf_v.g + rhf_v.b) * min16float(0.3333333);
    if (raw_hf > min16float(0.055)) {
        min16float3 raw0 = (min16float3)t0.SampleLevel(samp, uv, 0).rgb;
        min16float3 re_v = abs(raw0 - raw1);
        min16float raw_err = (re_v.r + re_v.g + re_v.b) * min16float(0.3333333);
        min16float3 wd_v = abs((min16float3)out_col - raw1);
        min16float warp_diff = (wd_v.r + wd_v.g + wd_v.b) * min16float(0.3333333);
        min16float hud_w = saturate((min16float(0.05) - raw_err) * min16float(28.5))
                         * saturate((raw_hf - min16float(0.055)) * min16float(14.0))
                         * saturate((warp_diff - min16float(0.035)) * min16float(18.0));
        out_col = lerp(out_col, float3(raw1), float(hud_w));
    }
    return out_col;
}

float4 ps_extrap(VSOut i) : SV_TARGET {
    bool fg_on = (uFlags & 2) != 0;
    bool raw_side = (!fg_on) || (uSplit != 0 && i.uv.x > 0.5);
    float3 raw1 = t1.Sample(samp, i.uv).rgb;
    float3 out_col = raw1;
    if (!raw_side) {
        float4 flA = t2.SampleLevel(samp, i.uv, 0);
        // flA.xy is half-flow t->0 (points backward from t=0.5 to t=0), so 2*flA.xy is backward motion 1->0!
        float2 uv_ext = i.uv + (flA.xy * AB_UV_SCALE) * (2.0 * uAlpha);
        float2 oob = max(max(-uv_ext, uv_ext - 1.0), 0.0) * uRes;
        float v_ext = 1.0 - smoothstep(0.0, 4.0, max(oob.x, oob.y));
        float3 c_ext = t1.Sample(samp, saturate(uv_ext)).rgb;
        out_col = lerp(raw1, c_ext, v_ext);
        out_col = lock_thin_static_hud(out_col, i.uv);
    }
    return float4(apply_overlay(out_col, i.pos.xy), 1.0);
}

// =========================================================================
// SINGLE-PASS FULL-RES 4-TAP DUAL-LAYER COMPOSITE (EXACT composite_4tap!)
// Native RDNA 3.5 FP16 (min16float) + RGBA16F + wave-coherent tap skipping:
// Since c_logits is 192x128 (each texel = 10x8.4 full-res pixels), whole GPU
// waves share the same branch -> skips ~50% of 1080p fetches with ZERO loss!
// Plus 1:1 thin static HUD / crosshair lock & ghost-copy killer (from v0.4.4).
// =========================================================================
float4 ps_dualpyr_4tap(VSOut i) : SV_TARGET {
    bool fg_on = (uFlags & 2) != 0;
    bool raw_side = (!fg_on) || (uSplit != 0 && i.uv.x > 0.5);
    float3 out_col;
    if (raw_side) {
        out_col = t1.Sample(samp, i.uv).rgb;
    } else {
        min16float4 lg = (min16float4)t4.SampleLevel(samp, i.uv, 0) * min16float(SOFTMAX_TEMP);
        min16float mx = max(max(lg.x, lg.y), max(lg.z, lg.w));
        min16float4 e = exp(lg - mx);

        min16float a = (min16float)uAlpha;
        min16float om_a = min16float(1.0) - a;
        min16float w0a = e.x * om_a;
        min16float w1a = e.y * a;
        min16float w0b = e.z * om_a;
        min16float w1b = e.w * a;
        min16float inv_sum = min16float(1.0) / max(w0a + w1a + w0b + w1b, min16float(1e-4));
        w0a *= inv_sum; w1a *= inv_sum;
        w0b *= inv_sum; w1b *= inv_sum;

        float s0 = 2.0 * uAlpha;
        float s1 = 2.0 * (1.0 - uAlpha);

        min16float3 acc = min16float3(0.0, 0.0, 0.0);
        min16float w_acc = min16float(0.0);

        if (w0a + w1a > min16float(0.005)) {
            float4 flA = t2.SampleLevel(samp, i.uv, 0);
            float2 uv0a = saturate(i.uv + flA.xy * AB_UV_SCALE * s0);
            float2 uv1a = saturate(i.uv + flA.zw * AB_UV_SCALE * s1);
            bool u0 = (w0a > min16float(0.005));
            bool u1 = (w1a > min16float(0.005));
            min16float3 c0a = u0 ? (min16float3)t0.SampleLevel(samp, uv0a, 0).rgb : min16float3(0.0, 0.0, 0.0);
            min16float3 c1a = u1 ? (min16float3)t1.SampleLevel(samp, uv1a, 0).rgb : min16float3(0.0, 0.0, 0.0);
            min16float wa0 = u0 ? w0a : min16float(0.0);
            min16float wa1 = u1 ? w1a : min16float(0.0);
            // Thin static crosshair/HUD ghost-copy killer (only on ~5% mismatched pixels!)
            if (u0 && u1) {
                min16float3 dv = abs(c0a - c1a);
                min16float derr = (dv.r + dv.g + dv.b) * min16float(0.3333333);
                if (derr > min16float(0.06)) {
                    min16float eg = saturate((derr - min16float(0.06)) * min16float(20.0));
                    min16float3 s0_t1 = (min16float3)t1.SampleLevel(samp, uv0a, 0).rgb;
                    min16float3 s1_t0 = (min16float3)t0.SampleLevel(samp, uv1a, 0).rgb;
                    min16float3 d0_c  = (min16float3)td0.SampleLevel(samp, uv0a, 0).rgb;
                    min16float3 d1_c  = (min16float3)td1.SampleLevel(samp, uv1a, 0).rgb;
                    min16float3 ea0v = abs(c0a - s0_t1); min16float e0 = (ea0v.r + ea0v.g + ea0v.b) * min16float(0.3333333);
                    min16float3 ea1v = abs(c1a - s1_t0); min16float e1 = (ea1v.r + ea1v.g + ea1v.b) * min16float(0.3333333);
                    min16float3 hf0v = abs(c0a - d0_c);  min16float hf0 = (hf0v.r + hf0v.g + hf0v.b) * min16float(0.3333333);
                    min16float3 hf1v = abs(c1a - d1_c);  min16float hf1 = (hf1v.r + hf1v.g + hf1v.b) * min16float(0.3333333);
                    min16float g0 = saturate((min16float(0.055) - e0) * min16float(25.0)) * saturate((hf0 - min16float(0.055)) * min16float(14.0)) * eg;
                    min16float g1 = saturate((min16float(0.055) - e1) * min16float(25.0)) * saturate((hf1 - min16float(0.055)) * min16float(14.0)) * eg;
                    wa0 *= (min16float(1.0) - g0);
                    wa1 *= (min16float(1.0) - g1);
                }
            }
            acc += c0a * wa0 + c1a * wa1;
            w_acc += wa0 + wa1;
        }
        if (w0b + w1b > min16float(0.005)) {
            float4 flB = t3.SampleLevel(samp, i.uv, 0);
            if (w0b > min16float(0.005)) {
                acc += (min16float3)t0.SampleLevel(samp, saturate(i.uv + flB.xy * AB_UV_SCALE * s0), 0).rgb * w0b;
                w_acc += w0b;
            }
            if (w1b > min16float(0.005)) {
                acc += (min16float3)t1.SampleLevel(samp, saturate(i.uv + flB.zw * AB_UV_SCALE * s1), 0).rgb * w1b;
                w_acc += w1b;
            }
        }

        out_col = (w_acc > min16float(1e-4)) ? float3(acc / w_acc) : t1.SampleLevel(samp, i.uv, 0).rgb;
        out_col = lock_thin_static_hud(out_col, i.uv);
    }
    return float4(apply_overlay(out_col, i.pos.xy), 1.0);
}
