# Pinned documents: relative pictures and links resolve against the file

A pinned report's `![after](ticket-panel-rework/after-dark.png)` is a path relative to the document. The file panel left it as written, so the browser resolved it against the app's origin: every picture was an underlined word that opened `localhost:7380/ticket-panel-rework/…png` and answered "Not Found".

In the file panel, a Markdown file's relative URL now leads from the file's own folder (`.` and `..` resolved, `%20` decoded):

- A picture is embedded at its own size within the panel's width, loaded as it comes into view; a click opens the image viewer. One that cannot load (missing, outside the readable roots) shows a placeholder with its alt text and path.
- A text link to a picture draws the picture with the link's words as its caption.
- A link to another file opens it in the same panel once the read succeeds; one the panel may not read stays plain words. `#heading` scrolls inside the document; `http(s)` links still open a tab.
- The chat's Markdown has no file, so its relative URLs are unchanged.

The server needed no change: pinned documents sit under the state dir, a readable root, and a `..` out of it is still refused (`api_files::serves_a_pinned_documents_pictures_from_its_own_folder_and_still_refuses_a_climb_out`).

_Screenshots for this report stay in the repository's private archive._
