// Shared by all shaders. Feature maps are stored as planes of four channels:
// index = offset + plane_index * plane + (y + 1) * stride + (x + 1).
// Every plane has a border of zeros that no shader writes to, so a 3x3
// convolution can read its zero padding without any bounds check.
#extension GL_EXT_shader_16bit_storage : require
#extension GL_EXT_control_flow_attributes : require
#if FP16
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#define real float16_t
#define real2 f16vec2
#define real4 f16vec4
#define realm4 f16mat4
#else
#define real float
#define real2 vec2
#define real4 vec4
#define realm4 mat4
#endif
