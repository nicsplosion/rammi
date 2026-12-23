#language slang 2026
// rammi rounded corners for kitty: pixels outside a rounded rectangle the size of the window
// become transparent, with a one-pixel soft edge. Only alpha changes and nothing moves, so it
// works on see-through windows. A compositor blur behind the window stays square unless it
// is given the same radius. Part of rammi, MIT OR Apache-2.0.

import kitty_custom_shader_types;

// Corner radius in device px (double it on a 2x screen).
static const float RADIUS = 10.0;

public float4
fragment_main(float4 color, KittyTextures t, KittyCustomShaderData d) {
    float2 size = float2(d.viewport_size_pixels);
    float2 p = t.pos * size;
    // Distance outside a rounded rectangle the size of the window (negative inside).
    float2 q = abs(p - size * 0.5) - (size * 0.5 - RADIUS);
    float outside = length(max(q, float2(0.0))) - RADIUS;
    return color * clamp(0.5 - outside, 0.0, 1.0);
}
