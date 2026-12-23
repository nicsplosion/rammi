#language slang 2026
// rammi chromatic aberration for kitty: red read from one side, blue from the other, like a
// CRT whose color guns are slightly out of line. Bright shapes get colored fringes; on
// see-through windows the fringes show as faint halos. Tune it with `var` lines in a
// pipeline file (see rammi-chromatic-aberration.pipeline). Part of rammi, MIT OR Apache-2.0.

import kitty_custom_shader_types;

// Red/blue split at the window's edges, in device px (double it on a 2x screen).
static const float SPLIT = 2.0;
// How the split is spread: 0 = the same everywhere (misaligned color guns), 1 = none at the
// centre, growing toward the edges (a curved lens).
static const float RADIAL = 0.65;
// Direction of the even part, in degrees: 0 = red to the right, 90 = red up.
static const float ANGLE = 0.0;

public float4
fragment_main(float4 color, KittyTextures t, KittyCustomShaderData d) {
    float2 size = float2(d.viewport_size_pixels);
    float a = radians(ANGLE);
    float2 even = float2(cos(a), sin(a));
    float2 lens = (t.pos - 0.5) * 2.0; // -1..1 from the centre
    float2 off = SPLIT * ((1.0 - RADIAL) * even + RADIAL * lens) / size;
    // Samples are premultiplied; the pipeline wants straight color back.
    float4 r = t.backbuffer.Sample(t.pos + off);
    float4 g = t.backbuffer.Sample(t.pos);
    float4 b = t.backbuffer.Sample(t.pos - off);
    float alpha = max(max(r.a, g.a), b.a);
    if (alpha <= 0.0) return color;
    return float4(float3(r.r, g.g, b.b) / alpha, alpha);
}
