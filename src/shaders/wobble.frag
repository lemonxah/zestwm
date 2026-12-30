precision highp float;

#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform sampler2D behind;
uniform float alpha;
uniform mat3 place;
uniform vec4 rest;
uniform vec4 cloth;
uniform mat4 across;
uniform mat4 down;
uniform vec4 behind_area;
uniform float behind_from;
uniform float presence;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

vec4 weights(float at) {
    float left = 1.0 - at;
    return vec4(left * left * left, 3.0 * left * left * at, 3.0 * left * at * at, at * at * at);
}

vec4 slopes(float at) {
    float left = 1.0 - at;
    return vec4(-3.0 * left * left, 3.0 * left * left - 6.0 * left * at, 6.0 * left * at - 3.0 * at * at, 3.0 * at * at);
}

void main() {
    vec2 at = (place * vec3(gl_FragCoord.xy, 1.0)).xy;
    vec2 part = (at - rest.xy) / rest.zw;
    for (int turn = 0; turn < 6; turn++) {
        vec2 near = clamp(part, 0.0, 1.0);
        vec2 moves = step(abs(part - near), vec2(0.0));
        vec4 wide = weights(near.x);
        vec4 high = weights(near.y);
        vec4 wide_slope = slopes(near.x);
        vec4 high_slope = slopes(near.y);
        vec2 pull = vec2(dot(high, across * wide), dot(high, down * wide));
        vec2 one = vec2(dot(high, across * wide_slope), dot(high, down * wide_slope)) * moves.x;
        vec2 other = vec2(dot(high_slope, across * wide), dot(high_slope, down * wide)) * moves.y;
        one.x += rest.z;
        other.y += rest.w;
        vec2 miss = rest.xy + part * rest.zw + pull - at;
        float whole = one.x * other.y - one.y * other.x;
        part -= vec2(other.y * miss.x - other.x * miss.y, one.x * miss.y - one.y * miss.x) / whole;
    }
    vec2 from = (rest.xy + part * rest.zw - cloth.xy) / cloth.zw;
    vec2 inside = step(vec2(0.0), from) * step(from, vec2(1.0));
    vec4 color = texture2D(tex, from) * alpha * inside.x * inside.y;
    float own = color.a;
    if (own > behind_from - 0.05 && behind_from < 1.5) {
        float all = presence * smoothstep(behind_from - 0.05, behind_from + 0.05, own);
        vec3 below = texture2D(behind, (gl_FragCoord.xy - behind_area.xy) / behind_area.zw).rgb;
        color = vec4(color.rgb + below * max(all - color.a, 0.0), max(all, color.a));
    }

#if defined(DEBUG_FLAGS)
    if (tint == 1.0) {
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
    }
#endif

    gl_FragColor = color;
}
