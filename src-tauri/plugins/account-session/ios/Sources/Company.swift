import Foundation
import Tauri
import UIKit
import WebKit

@_cdecl("init_plugin_account_session")
func initPlugin() -> Plugin { CompanyPlugin() }

public class CompanyPlugin: Plugin {
    private weak var host: WKWebView?
    private var sessions: [String: WKWebView] = [:]
    private let sites = ["Jett":"muse.ai","Hot":"muse.ai","Dot":"chatgpt.com","DeepSeek":"chat.deepseek.com"]
    public override func load(webview: WKWebView) { host = webview }

    @objc public func company(_ call: Invoke) {
        guard let r = try? call.parseArgs(Request.self) else { call.reject("site"); return }
        DispatchQueue.main.async {
            if r.name == "Instinct" { Bridge.shared.run(r, call); return }
            guard let domain = self.sites[r.name], let host = self.host, let parent = host.superview,
                  let url = URL(string: "https://"+domain+"/") else { call.reject("site"); return }
            let view: WKWebView
            if let existing = self.sessions[r.name] { view = existing }
            else {
                let idKey = "profile."+r.name
                let id = UserDefaults.standard.string(forKey:idKey).flatMap { UUID(uuidString:$0) } ?? UUID()
                UserDefaults.standard.set(id.uuidString,forKey:idKey)
                let config = WKWebViewConfiguration()
                config.websiteDataStore = WKWebsiteDataStore(forIdentifier:id)
                view = WKWebView(frame:host.frame,configuration:config)
                view.autoresizingMask = [.flexibleWidth,.flexibleHeight]
                view.customUserAgent = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1"
                view.allowsBackForwardNavigationGestures = true
                parent.insertSubview(view,belowSubview:host)
                self.sessions[r.name] = view
                view.load(URLRequest(url:url))
            }
            if r.action == "open" {
                let panel = UIView(frame:parent.bounds)
                panel.backgroundColor = .black
                panel.autoresizingMask = [.flexibleWidth,.flexibleHeight]
                parent.addSubview(panel)
                let done = UIButton(type:.system)
                done.setTitle("رجوع للمؤسسة",for:.normal)
                done.tintColor = UIColor(red:16/255,green:185/255,blue:129/255,alpha:1)
                done.addAction(UIAction { [weak panel,weak parent,weak view,weak host] _ in
                    if let view, let parent, let host {
                        view.removeFromSuperview()
                        view.translatesAutoresizingMaskIntoConstraints = true
                        view.frame = host.frame
                        parent.insertSubview(view,belowSubview:host)
                    }
                    panel?.removeFromSuperview()
                },for:.touchUpInside)
                panel.addSubview(done)
                panel.addSubview(view)
                done.translatesAutoresizingMaskIntoConstraints = false
                view.translatesAutoresizingMaskIntoConstraints = false
                NSLayoutConstraint.activate([
                    done.topAnchor.constraint(equalTo:panel.safeAreaLayoutGuide.topAnchor),
                    done.trailingAnchor.constraint(equalTo:panel.trailingAnchor,constant:-16),
                    done.heightAnchor.constraint(equalToConstant:48),
                    view.topAnchor.constraint(equalTo:done.bottomAnchor),
                    view.bottomAnchor.constraint(equalTo:panel.bottomAnchor),
                    view.leadingAnchor.constraint(equalTo:panel.leadingAnchor),
                    view.trailingAnchor.constraint(equalTo:panel.trailingAnchor)
                ])
                finish(call,true)
                return
            }
            guard view.url?.scheme == "https", view.url?.host == domain || view.url?.host == "www."+domain else {
                if r.action == "status" { finish(call,false) } else { call.reject("login") }
                return
            }
            let args = ["action":r.action,"text":r.text,"key":r.key,"name":r.name]
            view.callAsyncJavaScript("return ("+r.script+")(input)", arguments:["input":args],
                                     in:nil,in:.defaultClient) { result in
                switch result {
                case .success(let value): finish(call,value ?? false)
                case .failure: call.reject("site")
                }
            }
        }
    }
}
