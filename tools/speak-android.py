#!/usr/bin/env python3
"""Speaks into the emulator's microphone: 440 Hz, until it is stopped. For CI.

A CI machine has no microphone, so the tone goes in through the emulator's own control port.
The messages are few, so they are written here by hand (emulator_controller.proto: AudioPacket)."""
import math, struct, time
import grpc

RATE = 44100
BLOCK = RATE // 50


def field(number, value):
    if isinstance(value, bytes):
        return varint(number << 3 | 2) + varint(len(value)) + value
    return varint(number << 3) + varint(value)


def varint(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128])
        n >>= 7
    return out + bytes([n])


def packets():
    sixteen_bits, mono = 1, 0
    form = field(1, RATE) + field(2, mono) + field(3, sixteen_bits)
    at = 0
    while True:
        tone = struct.pack(f"<{BLOCK}h", *(int(12000 * math.sin(2 * math.pi * 440 * (at + i) / RATE)) for i in range(BLOCK)))
        at += BLOCK
        yield field(1, form) + field(3, tone)


said = None
while True:
    try:
        with grpc.insecure_channel("localhost:8554") as channel:
            grpc.channel_ready_future(channel).result(timeout=5)
            speak = channel.stream_unary("/android.emulation.control.EmulatorController/injectAudio", request_serializer=bytes, response_deserializer=bytes)
            speak(packets())
            print("the emulator ended the call", flush=True)
    except (grpc.RpcError, grpc.FutureTimeoutError) as e:
        why = f"{e.code()} {e.details()}" if isinstance(e, grpc.RpcError) else "nobody listens yet"
        if why != said:
            print(why, flush=True)
            said = why
    time.sleep(1)
