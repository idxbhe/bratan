// One instanced quad per cell background, decoration, cursor or glyph.
cbuffer Frame : register(b0) { float2 viewport; float2 pad; };

struct Inst {
    float2 pos : POS;     // top-left, pixels
    float2 size : SIZE;   // pixels
    float4 uv : UV;       // atlas u0 v0 u1 v1
    float4 color : COLOR; // straight RGBA
    uint kind : KIND;     // 0 solid, 1 mono glyph (tint by coverage), 2 color glyph (premultiplied), 3 image (straight), 4 rounded top
};

struct VsOut {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    float2 local : TEXCOORD1; // pixels from the quad's top-left
    float2 qsize : TEXCOORD2;
    nointerpolation float radius : TEXCOORD3;
    nointerpolation float4 params : TEXCOORD4;
    nointerpolation float stroke : TEXCOORD5;
    float4 color : COLOR;
    nointerpolation uint kind : KIND;
};

VsOut vs(Inst i, uint vid : SV_VertexID) {
    float2 c = float2(vid & 1, vid >> 1); // triangle strip corners
    float2 p = i.pos + c * i.size;
    VsOut o;
    o.pos = float4(p / viewport * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = lerp(i.uv.xy, i.uv.zw, c);
    o.local = c * i.size;
    o.qsize = i.size;
    o.radius = i.uv.x;
    o.params = i.uv;
    o.stroke = i.uv.y;
    o.color = i.color;
    o.kind = i.kind;
    return o;
}

// Distance from a point to the nearest rounded top corner's centre, or -1 when the point is along the
// flat part of the top edge between the two corners.
float top_corner(float2 local, float w, float r) {
    float cx = -1.0;
    if (local.x < r) cx = r;
    else if (local.x > w - r) cx = w - r;
    return (cx < 0.0) ? -1.0 : length(local - float2(cx, r));
}

Texture2D atlas : register(t0);
Texture2D img : register(t1);
SamplerState samp : register(s0);

float4 ps(VsOut i) : SV_Target {
    if (i.kind == 0) return float4(i.color.rgb * i.color.a, i.color.a);
    if (i.kind == 11) {
        float2 extent = i.qsize * 0.5;
        float2 q = abs(i.local - extent) - extent + i.radius;
        float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - i.radius;
        float coverage = saturate(0.5 - d);
        if (i.stroke > 0.0) coverage -= saturate(0.5 - d - i.stroke);
        float a = i.color.a * coverage;
        return float4(i.color.rgb * a, a);
    }
    if (i.kind >= 7 && i.kind <= 9) {
        // Signed distance to one continuous contour, from the content edge through the
        // concave foot, vertical side and rounded top of the selected card.
        float r = i.params.x;
        float left = i.params.y;
        float top = i.params.z;
        float right = left + i.params.w;
        float x = i.local.x;
        float y = i.local.y;
        float bottom = i.qsize.y;
        float side = max(left + 0.5 - x, x - (right - 0.5));
        float foot_r = r - 0.5;
        float foot_y = bottom - r;
        float d;
        if (y >= foot_y) {
            float cx = x < (left + right) * 0.5 ? left + 1.0 - r : right - 1.0 + r;
            if (x < left + 1.0 - r || x > right - 1.0 + r) {
                // Keep the neighboring bar opaque and the card fill absent outside the feet.
                d = i.kind == 7 ? 1.0 : (i.kind == 9 ? 0.0 : -1.0);
            } else {
                d = foot_r - length(float2(x - cx, y - foot_y));
            }
        } else if (y < top + r) {
            float cx = clamp(x, left + r, right - r);
            d = length(float2(x - cx, y - (top + r))) - (r - 0.5);
        } else {
            d = side;
        }
        // The border occupies the distance band [-0.5, 0.5]. Fill and bar
        // meet its inner and outer edges without independently rounded geometry.
        float m = i.kind == 7 ? saturate(d + 0.5)
            : i.kind == 8 ? saturate(-d - 0.5)
            : saturate(1.0 - abs(d));
        float a = i.color.a * m;
        return float4(i.color.rgb * a, a);
    }
    if (i.kind == 4) {
        // A rectangle rounded on its two top corners: the radius arrives in uv.x (pixels). With a
        // stroke (uv.y > 0) only a border of that width is painted, on the top and sides (never the
        // bottom), so what lies under the interior is untouched.
        float r = i.radius;
        float m = 1.0;
        if (i.local.y < r) {
            float d = top_corner(i.local, i.qsize.x, r);
            if (d >= 0.0) m = saturate(r - d + 0.5);
        }
        if (i.stroke > 0.0) {
            float s = i.stroke;
            float2 p = i.local - float2(s, s);
            float iw = i.qsize.x - 2.0 * s;
            float ih = i.qsize.y - s;
            float ri = max(r - s, 0.0);
            float mi = 0.0;
            if (p.x >= 0.0 && p.x <= iw && p.y >= 0.0 && p.y <= ih) {
                mi = 1.0;
                if (p.y < ri) {
                    float d = top_corner(p, iw, ri);
                    if (d >= 0.0) mi = saturate(ri - d + 0.5);
                }
            }
            m = saturate(m - mi);
        }
        float a = i.color.a * m;
        return float4(i.color.rgb * a, a);
    }
    if (i.kind == 5) {
        // The tab bar with a hole shaped like the selected tab's card: params = (radius, cx, cy, cw),
        // the card's top-left in this quad's pixels and its width (its height reaches the bar's bottom).
        float r = i.params.x;
        float2 c = float2(i.params.y, i.params.z);
        float cw = i.params.w;
        float ch = i.qsize.y - c.y;
        float2 p = i.local - c;
        float m = 0.0;
        if (p.x >= 0.0 && p.x <= cw && p.y >= 0.0 && p.y <= ch) {
            m = 1.0;
            if (p.y < r) {
                float d = top_corner(p, cw, r);
                if (d >= 0.0) m = saturate(r - d + 0.5);
            }
        }
        float a = i.color.a * (1.0 - m);
        return float4(i.color.rgb * a, a);
    }
    if (i.kind == 6) {
        // A stroked quarter (or full) circle: params = (radius, stroke, centre x, centre y) in pixels.
        float r = i.params.x;
        float sw = i.params.y;
        float2 c = float2(i.params.z, i.params.w);
        float d = abs(length(i.local - c) - r);
        float m = saturate(sw * 0.5 - d + 0.5);
        float a = i.color.a * m;
        return float4(i.color.rgb * a, a);
    }
    if (i.kind == 3) {
        float4 t = img.Sample(samp, i.uv);
        float a = t.a * i.color.a;
        return float4(t.rgb * i.color.rgb * a, a);
    }
    float4 t = atlas.Sample(samp, i.uv);
    if (i.kind == 2) {
        // Color glyphs are stored as premultiplied RGBA. Preserve their RGB and
        // apply the instance opacity only once.
        return t * i.color.a;
    }
    if (i.kind == 1) {
        float a = t.a * i.color.a;
        return float4(i.color.rgb * a, a);
    }
    float a = t.a * i.color.a;
    return float4(i.color.rgb * a, a);
}
