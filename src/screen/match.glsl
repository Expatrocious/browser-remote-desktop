// Counts for every square of 16 pixels how many of its pixels are not where the movement would have put them.
layout(local_size_x = 8, local_size_y = 16) in;
layout(binding = 0, r8) uniform restrict readonly image2D luma;
layout(binding = 2, r8) uniform restrict readonly image2D old_luma;
layout(std430, binding = 1) readonly restrict buffer Seen { uint found[]; };
layout(std430, binding = 2) writeonly restrict buffer Misses { uint misses[]; };
layout(location = 1) uniform int across;
layout(location = 2) uniform ivec2 moved;

shared uint wrong;

void main() {
    wrong = 0u;
    memoryBarrierShared();
    barrier();
    ivec2 p = ivec2(gl_GlobalInvocationID.xy) * ivec2(2, 1);
    for (int i = 0; i < 2; i++, p.x++) {
        ivec2 f = p + moved;
        if (any(greaterThanEqual(p, size))) continue;
        bool ok = all(greaterThanEqual(f, ivec2(0))) && all(lessThan(f, size));
        if (ok) {
            bool changed = (found[(f.y >> 5) * across + (f.x >> 5)] >> 31) != 0u;
            float was = changed ? imageLoad(old_luma, f).r : imageLoad(luma, f).r;
            ok = abs(was - imageLoad(luma, p).r) < 0.002;
        }
        if (!ok) atomicAdd(wrong, 1u);
    }
    memoryBarrierShared();
    barrier();
    if (gl_LocalInvocationIndex == 0u) misses[gl_WorkGroupID.y * gl_NumWorkGroups.x + gl_WorkGroupID.x] = wrong;
}
