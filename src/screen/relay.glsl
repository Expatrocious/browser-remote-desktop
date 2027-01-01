// A picture between the old page and the new one: the area has moved only a part of the way. What comes in at the edge
// is already the new page.
layout(local_size_x = 8, local_size_y = 8) in;
layout(binding = 0, r8) uniform restrict writeonly image2D luma;
layout(binding = 1, rg8) uniform restrict writeonly image2D chroma;
layout(binding = 2, r8) uniform restrict readonly image2D old_luma;
layout(binding = 3, rg8) uniform restrict readonly image2D old_chroma;
layout(std430, binding = 1) readonly restrict buffer Seen { uint found[]; };
layout(location = 1) uniform int across;
layout(location = 2) uniform ivec4 area;            // left, top, right, bottom
layout(location = 3) uniform int part;              // how far it is by now, an even number of rows
layout(location = 4) uniform int whole;             // how far it goes

int fresh_luma(ivec2 p) { return luma_of(px(p)); }

void main() {
    ivec2 q = area.xy / 2 + ivec2(gl_GlobalInvocationID.xy);        // squares of two by two
    ivec2 p = q * 2;
    if (any(greaterThanEqual(p, area.zw))) return;
    int y = p.y + part;
    bool before = y >= area.y && y + 1 < area.w;
    ivec2 f = ivec2(p.x, before ? y : y - whole);
    bool kept = before && (found[(f.y >> 5) * across + (f.x >> 5)] >> 31) != 0u;
    for (int i = 0; i < 4; i++) {
        ivec2 o = ivec2(i & 1, i >> 1);
        float v = kept ? imageLoad(old_luma, f + o).r : float(fresh_luma(f + o)) / 255.0;
        imageStore(luma, p + o, vec4(v));
    }
    vec2 c;
    if (kept) c = imageLoad(old_chroma, f / 2).rg;
    else c = vec2(chroma_of(px(f - ivec2(1, 0)), px(f), px(f + ivec2(1, 0)), px(f + ivec2(-1, 1)), px(f + ivec2(0, 1)), px(f + ivec2(1, 1)))) / 255.0;
    imageStore(chroma, q, vec4(c, 0.0, 0.0));
}
