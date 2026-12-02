import Darwin
import Foundation
import XCTest
@testable import OpenLess

/// Opt-in service smoke only: synthetic text -> configured LLM -> preview.
/// It does not exercise microphone, ASR, translation_requested or insertion.
nonisolated final class ConfiguredProviderSmokeTests: XCTestCase {
  @MainActor
  func testConfiguredProviderRoutingMetadata() async throws {
    guard ProcessInfo.processInfo.environment["OPENLESS_INSPECT_PROVIDER_ROUTE"] == "1" else {
      throw XCTSkip("Provider route inspection is disabled.")
    }
    let controller = AppController.shared
    let deadline = ProcessInfo.processInfo.systemUptime + 30
    while !controller.coreReady && ProcessInfo.processInfo.systemUptime < deadline {
      try await Task.sleep(nanoseconds: 100_000_000)
    }
    guard let config = controller.developer.configuration,
      let channel = config.channels.llm.first(where: { $0.id == config.active.llm }),
      let url = URL(string: channel.endpoint), let host = url.host else {
      XCTFail("No readable configured text service endpoint.")
      return
    }
    let local = host == "localhost" || host == "::1" || host.hasPrefix("127.")
      || host.hasSuffix(".localhost") || host.hasSuffix(".local")
    let fixtureName = [channel.id, channel.model, channel.name ?? ""].contains {
      $0.localizedCaseInsensitiveContains("fixture") || $0.localizedCaseInsensitiveContains("mock")
    }
    let attachment = XCTAttachment(string: "Endpoint scheme: \(url.scheme ?? "unknown")\nLoopback/local host: \(local)\nFixture/mock marker in channel metadata: \(fixtureName)")
    attachment.name = "Configured provider route classification"
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor
  func testConfiguredProviderTranslatesSyntheticTextToEnglish() async throws {
    guard ProcessInfo.processInfo.environment["OPENLESS_RUN_CONFIGURED_PROVIDER_SMOKE"] == "1" else {
      throw XCTSkip("Configured-provider smoke is disabled; explicit opt-in is required.")
    }
    executionTimeAllowance = 120
    let controller = AppController.shared
    let deadline = ProcessInfo.processInfo.systemUptime + 30
    var bridge: CoreBridge?
    while ProcessInfo.processInfo.systemUptime < deadline {
      if controller.coreReady, !controller.restarting,
        !controller.styleLibraryActivityBusy, !controller.developer.busy, !controller.library.busy,
        let current = controller.styleLibraryCore, !current.hasPendingControls {
        bridge = current
        break
      }
      try await Task.sleep(nanoseconds: 100_000_000)
    }
    guard let bridge else {
      XCTFail("The app Core did not become ready and idle within 30 seconds.")
      return
    }
    guard controller.developerMode else {
      XCTFail("The configured-provider smoke requires the app's existing developer configuration.")
      return
    }

    // Fixed test data only. Never read a text field, selection, history or clipboard.
    let input = "你好，世界。"
    let instruction = "Translate the supplied text into English only. Return only the English translation, without explanation, quotation marks, or any additional text."
    let data: Data
    do {
      data = try await bridge.control([
        "action": "rewrite", "text": input, "instruction": instruction,
      ])
    } catch {
      // Provider failures may contain server/endpoint details. Do not interpolate
      // the Error or response into XCTest output or attachments.
      XCTFail("Configured LLM rewrite failed. Check the provider, model and access in the app.")
      return
    }
    guard controller.styleLibraryCore === bridge else {
      XCTFail("The app Core changed while the synthetic request was running.")
      return
    }
    guard data.count <= 4096 else {
      XCTFail("The synthetic rewrite response exceeded its 4 KiB test bound.")
      return
    }
    struct Response: Decodable { let text: String }
    guard let response = try? JSONDecoder().decode(Response.self, from: data) else {
      XCTFail("The synthetic rewrite did not return the expected text response.")
      return
    }
    let result = response.text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !result.isEmpty, result.utf8.count <= 1024 else {
      XCTFail("The synthetic translation was empty or exceeded 1 KiB.")
      return
    }
    let letters = result.unicodeScalars.filter { CharacterSet.letters.contains($0) }
    guard !letters.isEmpty, letters.allSatisfy({ $0.isASCII }) else {
      XCTFail("The synthetic response was not English-only text.")
      return
    }
    let words = result.lowercased().split { !$0.isLetter }.map(String.init)
    guard words.contains("world"), words.contains(where: { ["hello", "hi", "greetings"].contains($0) }) else {
      XCTFail("The synthetic response did not preserve the expected greeting and world meaning.")
      return
    }

    // Optional evidence contains only fixed synthetic input and the bounded result.
    if ProcessInfo.processInfo.environment["OPENLESS_PROVIDER_SMOKE_ATTACH_RESULT"] == "1" {
      let attachment = XCTAttachment(string: "Input: \(input)\nResult: \(result)")
      attachment.name = "Synthetic configured-provider translation"
      attachment.lifetime = .keepAlways
      add(attachment)
    }
  }

  @MainActor
  func testFrontendBridgeModelSwitchDraftValidationAndPersistenceEndToEnd() async throws {
    final class LoopbackHTTPRecorder: @unchecked Sendable {
      let port: UInt16
      let replyText: String
      private let listenFD: Int32
      private let lock = NSLock()
      private var stopped = false
      private var recordedModels: [String] = []
      private var recordedPaths: [String] = []

      init(replyText: String) throws {
        self.replyText = replyText
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw POSIXError(.EIO) }
        var yes: Int32 = 1
        Darwin.setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
        let bindResult = withUnsafePointer(to: &addr) {
          $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
          }
        }
        guard bindResult == 0, Darwin.listen(fd, 16) == 0 else {
          Darwin.close(fd)
          throw POSIXError(.EIO)
        }
        var bound = sockaddr_in()
        var boundLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &bound) {
          $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            Darwin.getsockname(fd, $0, &boundLen)
          }
        }
        self.listenFD = fd
        self.port = UInt16(bigEndian: bound.sin_port)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
          self?.serveLoop()
        }
      }

      var endpoint: String { "http://127.0.0.1:\(port)/v1" }

      func modelsSnapshot() -> ([String], [String]) {
        lock.lock()
        defer { lock.unlock() }
        return (recordedModels, recordedPaths)
      }

      func stop() {
        lock.lock()
        let alreadyStopped = stopped
        stopped = true
        lock.unlock()
        if !alreadyStopped {
          Darwin.shutdown(listenFD, SHUT_RDWR)
          Darwin.close(listenFD)
        }
      }

      private func isStopped() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return stopped
      }

      private func serveLoop() {
        while !isStopped() {
          var clientAddr = sockaddr_in()
          var len = socklen_t(MemoryLayout<sockaddr_in>.size)
          let clientFD = withUnsafeMutablePointer(to: &clientAddr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
              Darwin.accept(listenFD, $0, &len)
            }
          }
          if clientFD < 0 { break }
          handleClient(clientFD)
        }
      }

      private func handleClient(_ fd: Int32) {
        defer { Darwin.close(fd) }
        var raw = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        let separator = Data("\r\n\r\n".utf8)
        var headerEnd: Int?
        while headerEnd == nil {
          let count = Darwin.recv(fd, &chunk, chunk.count, 0)
          if count <= 0 { break }
          raw.append(contentsOf: chunk[0..<count])
          if let range = raw.range(of: separator) {
            headerEnd = range.lowerBound
          }
        }
        guard let headerEnd else { return }
        let headerStr = String(data: raw.subdata(in: 0..<headerEnd), encoding: .utf8) ?? ""
        let lines = headerStr.components(separatedBy: "\r\n")
        let requestLine = lines.first ?? ""
        let path = requestLine.split(separator: " ").dropFirst().first.map(String.init) ?? ""
        let lower = headerStr.lowercased()
        let contentLength = lower
          .components(separatedBy: "\r\n")
          .first(where: { $0.hasPrefix("content-length:") })
          .flatMap { Int($0.dropFirst("content-length:".count).trimmingCharacters(in: .whitespaces)) }
        var body = raw.subdata(in: (headerEnd + 4)..<raw.count)
        if let contentLength {
          while body.count < contentLength {
            let count = Darwin.recv(fd, &chunk, chunk.count, 0)
            if count <= 0 { break }
            body.append(contentsOf: chunk[0..<count])
          }
          body = body.prefix(contentLength)
        }
        if let obj = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
           let model = obj["model"] as? String {
          lock.lock()
          recordedModels.append(model)
          recordedPaths.append(path)
          lock.unlock()
        }
        let isStream = lower.contains("text/event-stream")
        let httpReply: Data
        if isStream {
          let payload = #"{"choices":[{"delta":{"content":""# + replyText + #""},"finish_reason":"stop"}]}"#
          let sse = "data: \(payload)\n\ndata: [DONE]\n\n"
          let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: \(sse.utf8.count)\r\nConnection: close\r\n\r\n"
          httpReply = Data((head + sse).utf8)
        } else {
          let json = #"{"choices":[{"message":{"content":""# + replyText + #""}}]}"#
          let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \(json.utf8.count)\r\nConnection: close\r\n\r\n"
          httpReply = Data((head + json).utf8)
        }
        httpReply.withUnsafeBytes { ptr in
          if let base = ptr.baseAddress {
            _ = Darwin.send(fd, base, httpReply.count, 0)
          }
        }
      }
    }

    executionTimeAllowance = 120
    let server1 = try LoopbackHTTPRecorder(replyText: "reply-one")
    let server2 = try LoopbackHTTPRecorder(replyText: "reply-two")
    defer {
      server1.stop()
      server2.stop()
    }

    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("core-model-switch-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    var bridge = try await CoreBridge.open(directory: dir, developerMode: true)
    let developer = DeveloperSettings()
    developer.connect(bridge)
    let styleLibrary = StyleLibrary(core: bridge)
    await developer.refresh()
    await styleLibrary.loadTranslation(force: true)

    var createdIDs: [String] = []
    let ch1Data = await developer.performReturningData([
      "action": "saveChannel",
      "kind": "llm",
      "providerType": "custom",
      "name": "Bridge Test 1",
      "endpoint": server1.endpoint,
      "model": "model-a",
      "apiKey": "key-1",
    ])
    struct SaveOut: Decodable { let channelID: String }
    let ch1 = try JSONDecoder().decode(SaveOut.self, from: try XCTUnwrap(ch1Data)).channelID
    createdIDs.append(ch1)
    let ch1Activated = await developer.perform(["action": "setActive", "kind": "llm", "channelID": ch1])
    XCTAssertTrue(ch1Activated)
    _ = try await bridge.control(["action": "activateStyle", "id": "builtin.light"])
    await styleLibrary.refreshCapabilities()
    XCTAssertEqual(styleLibrary.capabilities?.llm.model, "model-a")

    // Initial session sends model-a.
    struct TranscriptOut: Decodable { let text: String }
    let r1 = try await bridge.control([
      "action": "processTranscript",
      "rawText": "hello world",
      "intent": ["kind": "dictation", "stylePackID": "builtin.light"],
    ])
    XCTAssertEqual(try JSONDecoder().decode(TranscriptOut.self, from: r1).text, "reply-one")
    XCTAssertEqual(server1.modelsSnapshot().0, ["model-a"])

    // Unsaved draft validation sends draft model without overwriting saved model-a.
    let draftOK = await developer.validate(
      kind: "llm",
      channelID: ch1,
      providerType: "custom",
      endpoint: server1.endpoint,
      model: "model-draft-only",
      apiKey: ""
    )
    XCTAssertTrue(draftOK)
    XCTAssertEqual(server1.modelsSnapshot().0, ["model-a", "model-draft-only"])
    XCTAssertEqual(developer.configuration?.channels.llm.first(where: { $0.id == ch1 })?.model, "model-a")

    // Same-channel edit A -> B sends model-b on next call and updates StyleLibrary capabilities.
    let ch1Updated = await developer.perform([
      "action": "saveChannel",
      "kind": "llm",
      "channelID": ch1,
      "providerType": "custom",
      "name": "Bridge Test 1",
      "endpoint": server1.endpoint,
      "model": "model-b",
    ])
    XCTAssertTrue(ch1Updated)
    await styleLibrary.refreshCapabilities()
    XCTAssertEqual(styleLibrary.capabilities?.llm.model, "model-b")

    let r2 = try await bridge.control([
      "action": "processTranscript",
      "rawText": "hello again",
      "intent": ["kind": "dictation", "stylePackID": "builtin.light"],
    ])
    XCTAssertEqual(try JSONDecoder().decode(TranscriptOut.self, from: r2).text, "reply-one")
    XCTAssertEqual(server1.modelsSnapshot().0, ["model-a", "model-draft-only", "model-b"])

    // Failed mutation must return false, surface error, and keep saved model-b intact.
    let failed = await developer.perform([
      "action": "setActive",
      "kind": "llm",
      "channelID": "nonexistent-channel",
    ])
    XCTAssertFalse(failed)
    XCTAssertNotNil(developer.error)
    XCTAssertEqual(developer.configuration?.active.llm, ch1)

    // Cross-channel switch ch1 -> ch2 (endpoint 2, model-c), plus reopen persistence.
    let ch2Data = await developer.performReturningData([
      "action": "saveChannel",
      "kind": "llm",
      "providerType": "custom",
      "name": "Bridge Test 2",
      "endpoint": server2.endpoint,
      "model": "model-c",
      "apiKey": "key-2",
    ])
    let ch2 = try JSONDecoder().decode(SaveOut.self, from: try XCTUnwrap(ch2Data)).channelID
    createdIDs.append(ch2)
    let ch2Activated = await developer.perform(["action": "setActive", "kind": "llm", "channelID": ch2])
    XCTAssertTrue(ch2Activated)

    // Reopen CoreBridge at same directory + DeveloperSettings refresh.
    await bridge.close()
    bridge = try await CoreBridge.open(directory: dir, developerMode: true)
    developer.connect(bridge)
    styleLibrary.connect(bridge)
    await developer.refresh()
    await styleLibrary.loadTranslation(force: true)
    await styleLibrary.refreshCapabilities()
    XCTAssertEqual(developer.configuration?.active.llm, ch2)
    XCTAssertEqual(styleLibrary.capabilities?.llm.model, "model-c")

    let r3 = try await bridge.control([
      "action": "processTranscript",
      "rawText": "after reopen",
      "intent": ["kind": "dictation", "stylePackID": "builtin.light"],
    ])
    XCTAssertEqual(try JSONDecoder().decode(TranscriptOut.self, from: r3).text, "reply-two")
    XCTAssertEqual(server2.modelsSnapshot().0, ["model-c"])

    // Cleanup test channels from simulator developer keychain.
    _ = try? await bridge.control(["action": "activateStyle", "id": "builtin.raw"])
    for id in createdIDs {
      _ = try? await bridge.control(["action": "deleteChannel", "kind": "llm", "channelID": id])
    }
    await bridge.close()
  }
}
