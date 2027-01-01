// One group looks at a tile of 32 x 32 pixels, each of its members at a square of two by two.
// The picture the encoder holds is the only memory of what the browser has: what differs from it has changed.
layout(local_size_x = 16, local_size_y = 16) in;
layout(binding = 0, r8) uniform restrict image2D luma;
layout(binding = 1, rg8) uniform restrict image2D chroma;
layout(binding = 2, r8) uniform restrict writeonly image2D old_luma;
layout(binding = 3, rg8) uniform restrict writeonly image2D old_chroma;
layout(std430, binding = 0) readonly restrict buffer Allow { uint allow[]; };
layout(std430, binding = 1) writeonly restrict buffer Seen { uint found[]; };
layout(location = 1) uniform int across;

shared uint differs;
shared uint detail;

void main() {
    differs = 0u;
    detail = 0u;
    memoryBarrierShared();
    barrier();

    ivec2 p = ivec2(gl_GlobalInvocationID.xy) * 2;
    vec3 a = px(p), b = px(p + ivec2(1, 0)), c = px(p + ivec2(0, 1)), d = px(p + ivec2(1, 1));
    vec3 l = px(p - ivec2(1, 0)), m = px(p + ivec2(-1, 1));
    ivec4 y8 = ivec4(luma_of(a), luma_of(b), luma_of(c), luma_of(d));
    ivec2 c8 = chroma_of(l, a, b, m, c, d);

    vec4 was = vec4(imageLoad(luma, p).r, imageLoad(luma, p + ivec2(1, 0)).r,
                    imageLoad(luma, p + ivec2(0, 1)).r, imageLoad(luma, p + ivec2(1, 1)).r);
    ivec2 q = ivec2(gl_GlobalInvocationID.xy);
    bool inside = all(lessThan(q, imageSize(chroma)));          // the last row of tiles may reach over the edge
    vec2 was_c = imageLoad(chroma, q).rg;
    if (inside && (any(notEqual(y8, ivec4(round(255.0 * was)))) || any(notEqual(c8, ivec2(round(255.0 * was_c)))))) atomicOr(differs, 1u);

    ivec4 step4 = abs(ivec4(y8.x - y8.y, y8.x - y8.z, y8.w - y8.y, y8.w - y8.z));
    uint s = uint(step4.x + step4.y + step4.z + step4.w);
    if (inside && s != 0u) atomicAdd(detail, s);

    memoryBarrierShared();
    barrier();

    uint tile = gl_WorkGroupID.y * uint(across) + gl_WorkGroupID.x;
    bool come = differs != 0u && (allow[tile >> 5] >> (tile & 31u) & 1u) != 0u;
    if (come && inside) {
        // what was there before is kept, in case the page only moved
        imageStore(old_luma, p, vec4(was.x));
        imageStore(old_luma, p + ivec2(1, 0), vec4(was.y));
        imageStore(old_luma, p + ivec2(0, 1), vec4(was.z));
        imageStore(old_luma, p + ivec2(1, 1), vec4(was.w));
        imageStore(old_chroma, q, vec4(was_c, 0.0, 0.0));
        imageStore(luma, p, vec4(y8.x) / 255.0);
        imageStore(luma, p + ivec2(1, 0), vec4(y8.y) / 255.0);
        imageStore(luma, p + ivec2(0, 1), vec4(y8.z) / 255.0);
        imageStore(luma, p + ivec2(1, 1), vec4(y8.w) / 255.0);
        imageStore(chroma, q, vec4(vec2(c8) / 255.0, 0.0, 0.0));
    }
    if (gl_LocalInvocationIndex == 0u) found[tile] = (differs << 31) | min(detail, 0x7fffffffu);
}
