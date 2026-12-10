<%@ Page Language="VB" %>
<p><%= Format(Now, "yyyy") %></p>
<script runat="server">
  Sub Page_Load(sender As Object, e As EventArgs)
    Dim x As Integer = 1 ' note
  End Sub
</script>
