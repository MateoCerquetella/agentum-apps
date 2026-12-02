import Foundation
import AVFoundation
import AudioToolbox
import CoreAudio

/// System audio through Core Audio process taps (macOS 14.2+).
///
/// ScreenCaptureKit was the only way to hear the other side of a call when
/// this sidecar was written, and macOS files that under Screen Recording. On
/// macOS 26 a plain helper executable cannot hold that grant at all (the OS
/// requires a real `.app` bundle), so the mic kept working while every call
/// came back with an empty system stream and the app kept asking for a
/// permission the user had already given.
///
/// Core Audio taps are audio-only: they ask for System Audio Recording, never
/// for the screen, and they work from this helper exactly like the microphone
/// does. `TCCAccessPreflight` in the same process is what `status` and
/// `request` report, so the app now checks the permission the capture path
/// actually uses.
final class SystemAudioTap {
    private let queue = DispatchQueue(label: "eardrop.system-audio-tap")
    private var tapID = AudioObjectID(kAudioObjectUnknown)
    private var aggregateID = AudioObjectID(kAudioObjectUnknown)
    private var ioProcID: AudioDeviceIOProcID?
    private var inFormat: AVAudioFormat?
    private var converter: AVAudioConverter?
    private var running = false
    private var bufferCount = 0

    func start() throws {
        guard #available(macOS 14.2, *) else {
            throw NSError(domain: "eardrop", code: 1, userInfo: [
                NSLocalizedDescriptionKey: "Core Audio taps require macOS 14.2",
            ])
        }
        guard !running else { return }
        bufferCount = 0

        // Leave Eardrop's own output out of the call, the way the old
        // ScreenCaptureKit path did. The parent is the app; the sidecar itself
        // plays nothing, but excluding both is cheap and exact.
        var excluded: [AudioObjectID] = []
        if let parent = Self.processObject(for: getppid()) { excluded.append(parent) }
        if let own = Self.processObject(for: getpid()) { excluded.append(own) }
        let description = CATapDescription(stereoGlobalTapButExcludeProcesses: excluded)
        description.uuid = UUID()
        description.muteBehavior = .unmuted
        description.isPrivate = true

        var tap = AudioObjectID(kAudioObjectUnknown)
        var err = AudioHardwareCreateProcessTap(description, &tap)
        guard err == noErr else {
            throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                NSLocalizedDescriptionKey: "create system audio tap: OSStatus \(err)",
            ])
        }
        tapID = tap

        do {
            var asbd = try Self.tapFormat(tap)
            guard let format = AVAudioFormat(streamDescription: &asbd) else {
                throw NSError(domain: "eardrop", code: 2, userInfo: [
                    NSLocalizedDescriptionKey: "unsupported system audio format",
                ])
            }
            inFormat = format
            guard let conv = monoConverter(from: format, firstChannel: false) else {
                throw NSError(domain: "eardrop", code: 3, userInfo: [
                    NSLocalizedDescriptionKey: "cannot convert system audio to 16 kHz mono",
                ])
            }
            converter = conv

            let outputUID = try Self.defaultSystemOutputUID()
            let aggregateUID = UUID().uuidString
            let aggregateDescription: [String: Any] = [
                kAudioAggregateDeviceNameKey: "Eardrop System Audio",
                kAudioAggregateDeviceUIDKey: aggregateUID,
                kAudioAggregateDeviceMainSubDeviceKey: outputUID,
                kAudioAggregateDeviceIsPrivateKey: true,
                kAudioAggregateDeviceIsStackedKey: false,
                kAudioAggregateDeviceTapAutoStartKey: true,
                kAudioAggregateDeviceSubDeviceListKey: [
                    [kAudioSubDeviceUIDKey: outputUID],
                ],
                kAudioAggregateDeviceTapListKey: [
                    [
                        kAudioSubTapDriftCompensationKey: true,
                        kAudioSubTapUIDKey: description.uuid.uuidString,
                    ],
                ],
            ]

            var aggregate = AudioObjectID(kAudioObjectUnknown)
            err = AudioHardwareCreateAggregateDevice(aggregateDescription as CFDictionary, &aggregate)
            guard err == noErr else {
                throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                    NSLocalizedDescriptionKey: "create system audio device: OSStatus \(err)",
                ])
            }
            aggregateID = aggregate

            var proc: AudioDeviceIOProcID?
            err = AudioDeviceCreateIOProcIDWithBlock(&proc, aggregate, queue) { [weak self] _, input, _, _, _ in
                self?.consume(input)
            }
            guard err == noErr, let proc else {
                throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                    NSLocalizedDescriptionKey: "create system audio callback: OSStatus \(err)",
                ])
            }
            ioProcID = proc

            err = AudioDeviceStart(aggregate, proc)
            guard err == noErr else {
                throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                    NSLocalizedDescriptionKey: "start system audio: OSStatus \(err)",
                ])
            }
            running = true
            FileHandle.standardError.write(Data("coreaudio: system tap started\n".utf8))
        } catch {
            stop()
            throw error
        }
    }

    func stop() {
        guard #available(macOS 14.2, *) else { return }
        if aggregateID != AudioObjectID(kAudioObjectUnknown) {
            if let proc = ioProcID {
                _ = AudioDeviceStop(aggregateID, proc)
                _ = AudioDeviceDestroyIOProcID(aggregateID, proc)
            }
            _ = AudioHardwareDestroyAggregateDevice(aggregateID)
        }
        if tapID != AudioObjectID(kAudioObjectUnknown) {
            _ = AudioHardwareDestroyProcessTap(tapID)
        }
        aggregateID = AudioObjectID(kAudioObjectUnknown)
        tapID = AudioObjectID(kAudioObjectUnknown)
        ioProcID = nil
        inFormat = nil
        converter = nil
        running = false
    }

    private func consume(_ input: UnsafePointer<AudioBufferList>?) {
        guard let input, let inFormat, let conv = converter else { return }
        guard let inBuffer = AVAudioPCMBuffer(
            pcmFormat: inFormat,
            bufferListNoCopy: input,
            deallocator: nil
        ) else { return }

        let frames = Int(inBuffer.frameLength)
        guard frames > 0 else { return }

        let ratio = targetSampleRate / inFormat.sampleRate
        let capacity = AVAudioFrameCount(Double(frames) * ratio + 1024)
        guard let out = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: capacity) else { return }

        var error: NSError?
        var supplied = false
        let status = conv.convert(to: out, error: &error) { _, state in
            if supplied { state.pointee = .noDataNow; return nil }
            supplied = true
            state.pointee = .haveData
            return inBuffer
        }
        if status == .error {
            if bufferCount == 0 {
                let message = error?.localizedDescription ?? "unknown"
                FileHandle.standardError.write(Data("coreaudio: convert error: \(message)\n".utf8))
            }
            bufferCount += 1
            return
        }
        guard let channels = out.floatChannelData else { return }

        let count = Int(out.frameLength)
        let samples = Array(UnsafeBufferPointer(start: channels[0], count: count))
        recordSysStats(samples: samples)
        guard let buffer = makeBuffer(samples) else { return }
        sysWriter.write(buffer)
        let written = sysFullWriter.write(buffer) ? count : 0
        if bufferCount == 0 {
            FileHandle.standardError.write(Data(
                "coreaudio: first buffer written to sysWriter (n=\(count) samples)\n".utf8
            ))
        }
        bufferCount += 1

        sysTiming.note(
            stamp: nil,
            arrival: hostSecondsNow(),
            inFrames: frames,
            inRate: inFormat.sampleRate,
            outFrames: written
        )
    }

    // MARK: - Core Audio property helpers

    private static func processObject(for pid: pid_t) -> AudioObjectID? {
        let system = AudioObjectID(kAudioObjectSystemObject)
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var process = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var pid = pid
        let err = AudioObjectGetPropertyData(
            system,
            &address,
            UInt32(MemoryLayout<pid_t>.size),
            &pid,
            &size,
            &process
        )
        guard err == noErr, process != AudioObjectID(kAudioObjectUnknown) else { return nil }
        return process
    }

    private static func tapFormat(_ tap: AudioObjectID) throws -> AudioStreamBasicDescription {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioTapPropertyFormat,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var value = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        let err = AudioObjectGetPropertyData(tap, &address, 0, nil, &size, &value)
        guard err == noErr else {
            throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                NSLocalizedDescriptionKey: "read system audio format: OSStatus \(err)",
            ])
        }
        return value
    }

    private static func defaultSystemOutputUID() throws -> String {
        let system = AudioObjectID(kAudioObjectSystemObject)
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultSystemOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var device = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        var err = AudioObjectGetPropertyData(system, &address, 0, nil, &size, &device)
        guard err == noErr else {
            throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                NSLocalizedDescriptionKey: "read default output device: OSStatus \(err)",
            ])
        }

        var uidAddress = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDeviceUID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var uid: CFString = "" as CFString
        var uidSize = UInt32(MemoryLayout<CFString>.size)
        err = withUnsafeMutablePointer(to: &uid) {
            AudioObjectGetPropertyData(device, &uidAddress, 0, nil, &uidSize, $0)
        }
        guard err == noErr else {
            throw NSError(domain: "eardrop", code: Int(err), userInfo: [
                NSLocalizedDescriptionKey: "read output device UID: OSStatus \(err)",
            ])
        }
        let value = uid as String
        guard !value.isEmpty else {
            throw NSError(domain: "eardrop", code: 4, userInfo: [
                NSLocalizedDescriptionKey: "default output device has no UID",
            ])
        }
        return value
    }
}
