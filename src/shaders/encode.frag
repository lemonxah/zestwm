precision highp float;

#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
uniform mat3 gamut;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec3 code = texture2D(tex, v_coords).rgb;
    vec3 shown = gamut * (sign(code) * pow(abs(code), vec3(2.2)));
    vec3 power = pow(clamp(shown, 0.0, 1.0), vec3(0.1593017578125));
    gl_FragColor = vec4(pow((0.8359375 + 18.8515625 * power) / (1.0 + 18.6875 * power), vec3(78.84375)), 1.0);
}
