import Foundation
import Security
import Tauri

struct Request: Decodable {
    let action, name, text, key, script: String
}

func finish(_ call: Invoke, _ value: Any) {
    guard let data = try? JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed]),
          let json = String(data: data, encoding: .utf8) else { call.reject("site"); return }
    call.resolve(["json": json])
}

final class Bridge: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    static let shared = Bridge()
    private let item: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "company.sawti.telegram",
        kSecAttrAccount as String: "bridge"
    ]
    private lazy var session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        return URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }()
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
    private func store(_ value: String) -> Bool {
        var attrs: [String: Any] = [kSecValueData as String: Data(value.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]
        let result = SecItemUpdate(item as CFDictionary, attrs as CFDictionary)
        if result != errSecItemNotFound { return result == errSecSuccess }
        attrs.merge(item) { a, _ in a }
        return SecItemAdd(attrs as CFDictionary, nil) == errSecSuccess
    }
    private func saved() -> String? {
        var query = item
        query[kSecReturnData as String] = true
        var data: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &data) == errSecSuccess,
              let bytes = data as? Data else { return nil }
        return String(data: bytes, encoding: .utf8)
    }
    private var task: URLSessionDataTask?
    func run(_ r: Request, _ call: Invoke) {
        if r.action == "cancel" { task?.cancel(); finish(call, true); return }
        if r.action == "status" { finish(call, saved() != nil); return }
        guard let token = r.action == "save" ? r.text : saved() else { call.reject("missing"); return }
        guard token.range(of: #"^[0-9]+:[A-Za-z0-9_-]{20,}$"#, options: .regularExpression) != nil
        else { call.reject("invalid"); return }
        let method: String
        var body: [String: Any] = [:]
        switch r.action {
        case "save": method = "getMe"
        case "dispatch":
            method = "sendMessage"
            body = ["chat_id": "@instinct_telegram_bot", "text": r.text]
        case "updates":
            method = "getUpdates"
            body = ["offset": Int(r.text) ?? 0, "timeout": 25, "allowed_updates": ["message"]]
        default: call.reject("denied"); return
        }
        guard let url = URL(string: "https://api.telegram.org/bot"+token+"/"+method) else { call.reject("invalid"); return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        task = session.dataTask(with: req) { data, response, _ in
            guard let code = (response as? HTTPURLResponse)?.statusCode else { call.reject("network"); return }
            guard code == 200, let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  obj["ok"] as? Bool == true, let result = obj["result"] else {
                let errors = [401:"invalid",404:"invalid",409:"conflict",429:"limit"]
                call.reject(errors[code] ?? (code >= 500 ? "network" : "denied"))
                return
            }
            if r.action == "save" {
                if self.store(token) { finish(call, true) } else { call.reject("storage") }
            } else { finish(call, result) }
        }
        task?.resume()
    }
}
