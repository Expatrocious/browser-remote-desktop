// The rows of some columns of tiles as numbers, before and now: how far a page moved can be read from them.
layout(local_size_x = 1, local_size_y = 64) in;
layout(binding = 0, r8) uniform restrict readonly image2D luma;
layout(binding = 2, r8) uniform restrict readonly image2D old_luma;
layout(std430, binding = 1) readonly restrict buffer Seen { uint found[]; };
layout(std430, binding = 2) writeonly restrict buffer Rows { uint rows[]; };
layout(location = 1) uniform int across;
layout(location = 2) uniform int column[16];

void main() {
    int y = int(gl_GlobalInvocationID.y);
    if (y >= size.y) return;
    int c = column[gl_WorkGroupID.x];
    bool changed = (found[(y >> 5) * across + c] >> 31) != 0u;
    uint now = 0u, old = 0u;
    bvec2 flat2 = bvec2(true);
    uint first_now = 0u, first_old = 0u;
    for (int i = 0; i < 32; i++) {
        ivec2 p = ivec2(c * 32 + i, y);
        uint n = uint(round(255.0 * imageLoad(luma, p).r));
        uint o = changed ? uint(round(255.0 * imageLoad(old_luma, p).r)) : n;
        if (i == 0) { first_now = n; first_old = o; }
        flat2 = bvec2(flat2.x && n == first_now, flat2.y && o == first_old);
        now = (now ^ n) * 0x01000193u;
        now ^= now >> 15;
        old = (old ^ o) * 0x01000193u;
        old ^= old >> 15;
    }
    uint at = (gl_WorkGroupID.x * uint(size.y) + uint(y)) * 2u;
    rows[at] = flat2.y ? 0u : old | 1u;
    rows[at + 1u] = flat2.x ? 0u : now | 1u;
}
