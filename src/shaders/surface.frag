precision highp float;

#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform sampler2D behind;
uniform float alpha;
uniform mat3 place;
uniform vec4 shape;
uniform vec4 corners;
#if defined(INNER)
uniform vec4 inner;
uniform vec4 inner_corners;
#endif
uniform vec4 behind_area;
uniform float behind_from;
uniform float presence;
uniform mat3 gamut;
uniform vec4 light;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float outside(vec2 at, vec4 area, vec4 round_by) {
    vec2 middle = area.zw * 0.5;
    vec2 from = at - area.xy - middle;
    vec2 side = from.x < 0.0 ? round_by.xw : round_by.yz;
    float corner = from.y < 0.0 ? side.x : side.y;
    vec2 past = abs(from) - middle + corner;
    return length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - corner;
}

vec3 decoded(vec3 code) {
    if (light.x < 1.5) {
        return sign(code) * pow(abs(code), vec3(light.y));
    }
    if (light.x < 2.5) {
        vec3 power = pow(clamp(code, 0.0, 1.0), vec3(1.0 / 78.84375));
        return pow(max(power - 0.8359375, 0.0) / (18.8515625 - 18.6875 * power), vec3(1.0 / 0.1593017578125));
    }
    return code;
}

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    float own = color.a;
    if (light.x > 0.5 && own > 0.0) {
        vec3 shown = gamut * decoded(color.rgb / own);
        float most = max(shown.r, max(shown.g, shown.b));
        if (light.w > 0.0 && most > light.z) {
            float over = most - light.z;
            shown *= (light.z + over / (1.0 + over * light.w)) / most;
        }
        color.rgb = sign(shown) * pow(abs(shown), vec3(1.0 / 2.2)) * own;
    }
    color *= alpha;
    if (own > behind_from - 0.05 && behind_from < 1.5) {
        float all = presence * smoothstep(behind_from - 0.05, behind_from + 0.05, own);
        vec3 below = texture2D(behind, (gl_FragCoord.xy - behind_area.xy) / behind_area.zw).rgb;
        color = vec4(color.rgb + below * max(all - color.a, 0.0), max(all, color.a));
    }
    vec2 at = (place * vec3(gl_FragCoord.xy, 1.0)).xy;
    color *= clamp(0.5 - outside(at, shape, corners), 0.0, 1.0);
#if defined(INNER)
    color *= clamp(0.5 - outside(at, inner, inner_corners), 0.0, 1.0);
#endif

#if defined(DEBUG_FLAGS)
    if (tint == 1.0) {
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
    }
#endif

    gl_FragColor = color;
}
