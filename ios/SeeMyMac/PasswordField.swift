import SwiftUI

/// A password field with an eye button that shows the password typed so far, and hides it
/// again. It starts hidden every time it appears.
struct PasswordField: View {
    let title: String
    @Binding var text: String
    @State private var revealed = false
    @FocusState private var focused: Bool

    init(_ title: String, text: Binding<String>) {
        self.title = title
        _text = text
    }

    var body: some View {
        HStack {
            Group {
                if revealed {
                    TextField(title, text: $text)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                } else {
                    SecureField(title, text: $text)
                }
            }
            .textContentType(.password)
            .focused($focused)
            Button(revealed ? "Hide Password" : "Show Password",
                   systemImage: revealed ? "eye.slash" : "eye") {
                // Keep the keyboard up when switching between the two fields.
                let wasFocused = focused
                revealed.toggle()
                if wasFocused { focused = true }
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .foregroundStyle(revealed ? Color.accentColor : .secondary)
        }
    }
}
