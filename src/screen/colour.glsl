layout(binding = 0) uniform sampler2D desk;
layout(location = 0) uniform ivec2 size;
layout(location = 20) uniform int still;             // 1: the colours of a plain picture (JPEG), not those of a video

vec3 px(ivec2 p) { return texelFetch(desk, clamp(p, ivec2(0), size - 1), 0).rgb; }

// BT.709, limited range, as every browser reads it
const vec3 Y = vec3(0.2126, 0.7152, 0.0722);

// BT.601, full range: what a JPEG is made of
const vec3 J = vec3(0.299, 0.587, 0.114);

int luma_of(vec3 c) { return still != 0 ? int(round(255.0 * dot(c, J))) : int(round(16.0 + 219.0 * dot(c, Y))); }

// a colour sample sits on the left pixel of its square, between the two rows (in a JPEG in the middle)
ivec2 chroma_of(vec3 l, vec3 a, vec3 b, vec3 m, vec3 c, vec3 d) {
    if (still != 0) {
        vec3 all = (a + b + c + d) / 4.0;
        float j = dot(all, J);
        return min(ivec2(round(128.0 + 255.0 * vec2((all.b - j) / 1.772, (all.r - j) / 1.402))), ivec2(255));
    }
    vec3 mean = (l + 2.0 * a + b + m + 2.0 * c + d) / 8.0;
    float y = dot(mean, Y);
    return ivec2(round(128.0 + 224.0 * vec2((mean.b - y) / 1.8556, (mean.r - y) / 1.5748)));
}
