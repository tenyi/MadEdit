<%@ Page Language="C#" AutoEventWireup="true" CodeBehind="Default.aspx.cs" %>
<%-- server comment <% not code %> --%>
<html><body>
<asp:Label ID="lbl" runat="server" Text='<%# Eval("Name") %>' />
<p><%= DateTime.Now.ToString("yyyy") %></p>
<script runat="server">
  protected void Page_Load(object sender, EventArgs e) { int x = 1; }
</script>
<script>var y = 2;</script>
</body></html>
